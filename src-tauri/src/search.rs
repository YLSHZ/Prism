//! 搜索引擎：目录索引、多级分类、快速检索、磁盘缓存 v2、增量重扫
//!
//! 索引以「目录快照」为单位组织：每个目录持有一份直接子项条目 + 目录自身
//! 的 mtime（毫秒）基线。全量扫描重建全部快照；增量重扫只对 mtime 变化的
//! 目录重新枚举，未变化的目录沿用旧快照，从磁盘 tree walk 降到属性级比对。

use crate::types::*;
use chrono::Local;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, OnceLock};
use tauri::Emitter;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_NOTIFY_ENUM_DIR, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FindClose, FindFirstFileExW, FindNextFileW, FindExInfoBasic, FindExSearchNameMatch,
    GetFileAttributesExW, GetFileExInfoStandard, FIND_FIRST_EX_LARGE_FETCH, FILE_ACTION_ADDED,
    FILE_ACTION_REMOVED, FILE_ACTION_RENAMED_NEW_NAME,
    FILE_ACTION_RENAMED_OLD_NAME, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_INFORMATION,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    ReadDirectoryChangesW, WIN32_FILE_ATTRIBUTE_DATA, WIN32_FIND_DATAW,
};
use windows_sys::Win32::System::Threading::Sleep;

/// 跳过扫描的系统目录片段
const SKIP_DIRS: [&str; 3] = ["$RECYCLE.BIN", "System Volume Information", "$SysReset"];

/// WIN32_FIND_DATAW.dwFileAttributes 位
const ATTR_DIRECTORY: u32 = 0x10;
const ATTR_HIDDEN: u32 = 0x2;
const ATTR_REPARSE: u32 = 0x400;

/// FILETIME(1601-01-01) 与 Unix 纪元(1970-01-01) 之间的 100ns 间隔数
const UNIX_EPOCH_FILETIME: u64 = 116_444_736_000_000_000;

/// v2 缓存文件魔数
const CACHE_MAGIC: &[u8; 4] = b"GS3\0";

/// 增量重扫 git 交换消息：Visited=目录已比对且未变（沿用旧快照），
/// Snapshot=目录已重建（携带新快照）
enum IncMsg {
    Visited(String),
    Snapshot(DirSnapshot),
}

/// 增量基线：目录 mtime + 直接子目录列表（从旧快照提取，轻量克隆）
#[derive(Clone)]
struct Baseline {
    mtime_ms: i64,
    subdirs: Vec<String>,
}

#[derive(Default)]
pub struct RootIndex {
    /// 平铺条目视图（搜索/统计用），由 dirs 展平而来
    pub entries: Vec<FileEntry>,
    /// 目录快照：display path -> 快照
    pub dirs: HashMap<String, DirSnapshot>,
    pub done: bool,
    /// 分类统计缓存：索引不变时避免反复全量遍历
    pub stats: Option<SearchStats>,
    /// 目录快照已被监听事件更新、entries/stats 待与 dirs 同步（惰性展平）
    pub dirty: bool,
}

/// ASCII 大小写不敏感的子串匹配（零堆分配）
fn contains_ascii_ci(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.len() > h.len() {
        return false;
    }
    'outer: for i in 0..=(h.len() - n.len()) {
        for j in 0..n.len() {
            if h[i + j].to_ascii_lowercase() != n[j].to_ascii_lowercase() {
                continue 'outer;
            }
        }
        return true;
    }
    false
}

/// ASCII 大小写不敏感比较（零堆分配）
fn cmp_ascii_ci(a: &str, b: &str) -> std::cmp::Ordering {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let n = ab.len().min(bb.len());
    for i in 0..n {
        let x = ab[i].to_ascii_lowercase();
        let y = bb[i].to_ascii_lowercase();
        if x != y {
            return x.cmp(&y);
        }
    }
    ab.len().cmp(&bb.len())
}

pub struct SearchEngine {
    indexes: Mutex<HashMap<String, Arc<Mutex<RootIndex>>>>,
    active: Mutex<HashSet<String>>,
    cache_dir: PathBuf,
    /// 正在监听的盘（root key）→ 线程健康标志（回收错误退出的线程槽位）
    watchers: Mutex<HashMap<String, Arc<AtomicBool>>>,
    /// 监听事件节流写盘的最近时间（unix 秒）
    last_cache_write: Mutex<i64>,
    /// 启动阶段正在后台加载缓存的盘（root key），加载完成前拒绝全量扫描
    loading: Mutex<HashSet<String>>,
}

static ENGINE: OnceLock<Arc<SearchEngine>> = OnceLock::new();
/// 首次指定的缓存目录。Tauri 在 setup 之前就会创建窗口，前端脚本可能抢先
/// 调用 root_indexed / cache_loading 等命令，因此 engine() 需能惰性初始化，
/// 否则会出现 “engine not initialized” 的 panic（WebView2 回调线程中不可 unwind）。
static ENGINE_CACHE_DIR: OnceLock<PathBuf> = OnceLock::new();

fn default_cache_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(std::env::temp_dir)
        .join("index-cache")
}

fn build_engine() -> Arc<SearchEngine> {
    let cache_dir = ENGINE_CACHE_DIR
        .get()
        .cloned()
        .unwrap_or_else(default_cache_dir);
    fs::create_dir_all(&cache_dir).ok();
    Arc::new(SearchEngine {
        indexes: Mutex::new(HashMap::new()),
        active: Mutex::new(HashSet::new()),
        cache_dir,
        watchers: Mutex::new(HashMap::new()),
        last_cache_write: Mutex::new(0),
        loading: Mutex::new(HashSet::new()),
    })
}

pub fn init_engine(cache_dir: PathBuf) {
    let _ = ENGINE_CACHE_DIR.set(cache_dir);
    let _ = ENGINE.get_or_init(build_engine);
}

/// 启动阶段在后台线程逐盘加载磁盘缓存（兼容 v1/v2），避免阻塞 UI 主线程。
/// 每盘加载完成立即发 index://changed 让前端刷新该盘；全部加载完成后
/// 统一启动实时监听并刷新过期缓存。
pub fn load_all_caches(app: &tauri::AppHandle) {
    let engine = Arc::clone(engine());
    let app = app.clone();
    let cache_dir = engine.cache_dir.clone();
    std::thread::spawn(move || {
        // 1) 枚举缓存文件名，反解出根路径
        let mut roots: Vec<String> = Vec::new();
        if let Ok(rd) = fs::read_dir(&cache_dir) {
            for de in rd.flatten() {
                let name = de.file_name().to_string_lossy().to_string();
                if let Some(hex) = name
                    .strip_prefix("index_")
                    .and_then(|s| s.strip_suffix(".bin"))
                {
                    if let Some(root) = decode_root(hex) {
                        roots.push(root);
                    }
                }
            }
        }
        // 2) 逐盘加载，每盘完成即通知前端（前端再查 root_indexed 已就绪）
        for root in roots {
            let key = normalize_root(&root);
            engine.loading.lock().unwrap().insert(key.clone());
            let ok = engine.load_cache(&root);
            engine.loading.lock().unwrap().remove(&key);
            if ok {
                let _ = app.emit("index://changed", IndexChanged { root: key });
            }
        }
        // 2.5) 全部缓存加载完成：通知前端清除「正在加载缓存索引」提示
        let _ = app.emit("index://loaded", IndexChanged { root: String::new() });
        // 3) 对已加载缓存的盘启动实时监听（秒开 + 重启后监听即刻生效）
        engine.watch_all_cached(&app);
        // 4) 缓存过期自动刷新：对非当天生成的缓存盘静默后台增量重扫
        refresh_stale_caches(&cache_dir, &app);
    });
}

/// 该盘缓存是否正在后台加载中（启动阶段，尚未就绪不可扫描）
pub fn cache_loading(root: &str) -> bool {
    let key = normalize_root(root);
    engine().loading.lock().unwrap().contains(&key)
}

/// 从 hex 文件名解码根路径
fn decode_root(hex: &str) -> Option<String> {
    if hex.len() % 2 != 0 {
        return None;
    }
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    for i in (0..hex.len()).step_by(2) {
        let b = u8::from_str_radix(&hex[i..i + 2], 16).ok()?;
        bytes.push(b);
    }
    String::from_utf8(bytes).ok()
}

/// 缓存过期自动刷新：启动仍加载缓存秒开，随后对"非当天生成"的缓存盘
/// 在后台各自静默增量重扫一次（v2 基线命中则只重建变化的目录；v1 缓存
/// 无真实基线 → 首轮近似全量并升级为 v2）。
pub fn refresh_stale_caches(cache_dir: &Path, app: &tauri::AppHandle) {
    let today = Local::now().date_naive();
    if let Ok(rd) = fs::read_dir(cache_dir) {
        for de in rd.flatten() {
            let name = de.file_name().to_string_lossy().to_string();
            let Some(hex) = name
                .strip_prefix("index_")
                .and_then(|s| s.strip_suffix(".bin"))
            else {
                continue;
            };
            // 非当天生成的缓存视为过期（取不到 mtime 也视为过期，重扫更保险）
            let stale = match de.metadata().and_then(|m| m.modified()) {
                Ok(mt) => {
                    let dt: chrono::DateTime<chrono::Local> = mt.into();
                    dt.date_naive() != today
                }
                Err(_) => true,
            };
            if stale {
                if let Some(root) = decode_root(hex) {
                    // 增量重扫；完成会重写缓存（mtime 变为今天），当天重复启动不再触发
                    engine().start_scan(root, false, app.clone());
                }
            }
        }
    }
}

pub fn engine() -> &'static Arc<SearchEngine> {
    ENGINE.get_or_init(build_engine)
}

/// display 路径 -> 绝对路径（\\?\ 前缀，支持超长路径）
fn abs_of(display: &str) -> String {
    if display.starts_with("\\\\?\\") {
        display.to_string()
    } else {
        format!("\\\\?\\{}", display)
    }
}

/// 目录名是否命中跳过列表（按名称精确匹配，避免全路径字符串开销）
fn should_skip_dir(name: &str) -> bool {
    SKIP_DIRS.iter().any(|d| name.eq_ignore_ascii_case(d))
}

/// FILETIME 高低位 -> unix 毫秒
fn filetime_to_ms(high: u32, low: u32) -> i64 {
    let filetime = ((high as u64) << 32) | low as u64;
    if filetime >= UNIX_EPOCH_FILETIME {
        ((filetime - UNIX_EPOCH_FILETIME) / 10_000) as i64
    } else {
        0
    }
}

/// 读取目录自身的最后写入时间（unix 毫秒）；目录不存在/不可达返回 None
fn dir_mtime_ms(abs: &str) -> Option<i64> {
    let wide: Vec<u16> = abs.encode_utf16().chain(std::iter::once(0)).collect();
    let mut data: WIN32_FILE_ATTRIBUTE_DATA = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        GetFileAttributesExW(
            wide.as_ptr(),
            GetFileExInfoStandard,
            &mut data as *mut WIN32_FILE_ATTRIBUTE_DATA as *mut std::ffi::c_void,
        )
    };
    if ok == 0 {
        return None;
    }
    Some(filetime_to_ms(
        data.ftLastWriteTime.dwHighDateTime,
        data.ftLastWriteTime.dwLowDateTime,
    ))
}

/// 枚举一个目录的全部直接子项（含子目录条目本身），并返回子目录绝对/显示路径。
/// 目录可访问但为空（FindFirst 失败）时视为空目录；ENUM 与属性读取都失败时为 None。
fn enumerate_dir(
    abs_dir: &str,
    display_dir: &str,
    now: i64,
) -> Option<(Vec<FileEntry>, Vec<(String, String)>)> {
    let mut pattern: Vec<u16> = abs_dir.encode_utf16().chain(std::iter::once(0)).collect();
    // pattern = abs_dir + "\*" + 0
    pattern.pop();
    pattern.extend([b'\\' as u16, b'*' as u16, 0]);

    let mut fd32: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe {
        FindFirstFileExW(
            pattern.as_ptr(),
            FindExInfoBasic,
            &mut fd32 as *mut WIN32_FIND_DATAW as *mut std::ffi::c_void,
            FindExSearchNameMatch,
            std::ptr::null_mut(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        // 空目录或访问拒绝：视为本目录无内容（有权限属性但不可枚举）
        return Some((Vec::new(), Vec::new()));
    }
    let mut entries: Vec<FileEntry> = Vec::with_capacity(32);
    let mut subdirs: Vec<(String, String)> = Vec::new();
    let mut found = true;
    while found {
        // 文件名（保留大小写，转 String）
        let name = {
            let mut end = 0usize;
            while end < fd32.cFileName.len() && fd32.cFileName[end] != 0 {
                end += 1;
            }
            String::from_utf16_lossy(&fd32.cFileName[..end])
        };
        if name != "." && name != ".." {
            let is_dir = fd32.dwFileAttributes & ATTR_DIRECTORY != 0;
            // 系统目录整体跳过（不索引也不深入）
            let skip = is_dir && should_skip_dir(&name);
            let is_hid = !skip
                && (fd32.dwFileAttributes & ATTR_HIDDEN != 0 || name.starts_with('.'));
            let len = if is_dir {
                0
            } else {
                ((fd32.nFileSizeHigh as u64) << 32) | fd32.nFileSizeLow as u64
            };
            let modified = filetime_to_ms(
                fd32.ftLastWriteTime.dwHighDateTime,
                fd32.ftLastWriteTime.dwLowDateTime,
            ) / 1000;
            let ext = if is_dir {
                String::new()
            } else {
                let dot = name.rfind('.');
                match dot {
                    Some(i) if i > 0 => name[i + 1..].to_lowercase(),
                    _ => String::new(),
                }
            };
            let category = categorize_idx(&ext, is_dir);
            let size_class = size_class_idx(len);
            let _ = now;

            let display = if display_dir.is_empty() {
                name.clone()
            } else if display_dir.ends_with('\\') {
                // 根目录（"C:\"）直接拼接，避免出现双反斜杠
                format!("{}{}", display_dir, name)
            } else {
                format!("{}\\{}", display_dir, name)
            };

            if !skip {
                entries.push(FileEntry {
                    path: display.clone(),
                    size: len,
                    modified,
                    is_dir,
                    hidden: is_hid,
                    category,
                    size_class,
                });
            }

            if is_dir && !skip {
                // 去掉重解析点（符号链接目录）避免循环
                if fd32.dwFileAttributes & ATTR_REPARSE == 0 {
                    subdirs.push((format!("{}\\{}", abs_dir, name), display));
                }
            }
        }
        unsafe {
            found = FindNextFileW(handle, &mut fd32) != 0;
        }
    }
    unsafe { FindClose(handle) };
    Some((entries, subdirs))
}

/// 折叠 display 路径中的连续反斜杠为单个（兼容历史缓存中根目录拼接产生的 "\\"）
fn collapse_bs(s: &str) -> String {
    if !s.contains("\\\\") {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut prev_bs = false;
    for ch in s.chars() {
        if ch == '\\' {
            if prev_bs {
                continue;
            }
            prev_bs = true;
        } else {
            prev_bs = false;
        }
        out.push(ch);
    }
    out
}

impl SearchEngine {
    fn cache_file(&self, root: &str) -> PathBuf {
        let norm = normalize_root(root);
        let hex: String = norm
            .as_bytes()
            .iter()
            .map(|b| format!("{:02x}", b))
            .collect();
        self.cache_dir.join(format!("index_{}.bin", hex))
    }

    /// 由目录快照重建平铺条目视图
    fn rebuild_flat(ri: &mut RootIndex) {
        // 内存优化：不再复制一份平铺条目（旧实现会多占一份与快照等量的内存）。
        // 搜索与统计直接遍历 dirs，这里只复位状态。
        ri.entries = Vec::new();
        ri.stats = None;
        ri.dirty = false;
    }

    /// 目录快照被实时监听更新后，平铺视图为脏：读取前惰性重建一次，
    /// 避免高频文件事件时每批都全量克隆铺垫条目（事件风暴下消耗可控）。
    #[allow(dead_code)]
    fn ensure_flat(ri: &mut RootIndex) {
        if ri.dirty {
            Self::rebuild_flat(ri);
        }
    }

    /// 从 v1（平铺 Vec<FileEntry>）构造目录快照：按父路径分组，
    /// 目录条目自身的 modified 即该目录当时的 mtime（秒），近似为毫秒基线。
    fn upgrade_v1(&self, key: &str, entries: Vec<FileEntry>) -> HashMap<String, DirSnapshot> {
        let mut grouped: HashMap<String, Vec<FileEntry>> = HashMap::new();
        for mut e in entries {
            e.path = collapse_bs(&e.path);
            let parent = match e.path.rfind('\\') {
                Some(i) if i > 0 => e.path[..i].to_string(),
                _ => key.to_string(),
            };
            grouped.entry(parent).or_default().push(e);
        }
        let now = Local::now().timestamp();
        let mut dirs = HashMap::with_capacity(grouped.len());
        for (p, es) in grouped {
            // 该目录条目（本组内 is_dir 且完整路径 == p）的 modified 即目录 mtime；
            // v1 无目录条目时基线置 0（未知），下次增量视为变化、重建后真实化。
            let mtime_ms = es
                .iter()
                .find(|e| e.is_dir && e.path == p)
                .map(|e| e.modified * 1000)
                .unwrap_or(0);
            let _ = now;
            dirs.insert(
                p.clone(),
                DirSnapshot {
                    path: p,
                    mtime_ms,
                    entries: es,
                    // v1 不含子目录信息：由重建/增量时重新获得
                },
            );
        }
        dirs
    }

    /// 加载磁盘缓存（秒开）。v1/v2 均兼容：v2 直接读目录快照；
    /// v1 升级为快照结构并在本次加载后立即写回 v2。
    pub fn load_cache(&self, root: &str) -> bool {
        if root.is_empty() || !Path::new(root).exists() {
            return false;
        }
        let key = normalize_root(root);
        let cf = self.cache_file(&key);
        if !cf.exists() {
            return false;
        }
        let bytes = match fs::read(&cf) {
            Ok(b) => b,
            Err(_) => return false,
        };
        let is_v2 = bytes.starts_with(CACHE_MAGIC);
        let mut dirs: Option<HashMap<String, DirSnapshot>> = None;
        if is_v2 {
            if let Ok(cache) = bincode::deserialize::<CacheV2>(&bytes[CACHE_MAGIC.len()..]) {
                let mut map = HashMap::with_capacity(cache.dirs.len());
                for s in cache.dirs {
                    let path = collapse_bs(&s.path);
                    let mut snap = s;
                    snap.path = collapse_bs(&snap.path);
                    for e in snap.entries.iter_mut() {
                        e.path = collapse_bs(&e.path);
                    }
                    map.insert(path, snap);
                }
                dirs = Some(map);
            }
        } else if let Ok(entries) = bincode::deserialize::<Vec<FileEntry>>(&bytes) {
            // v1 升级为 v2 结构；返回前写回 v2
            dirs = Some(self.upgrade_v1(&key, entries));
            self.write_cache_v2(&key, dirs.as_ref().unwrap());
        }
        let Some(dirs) = dirs else {
            return false;
        };

        let mut idx = self.indexes.lock().unwrap();
        let slot = idx
            .entry(key.clone())
            .or_insert_with(|| Arc::new(Mutex::new(RootIndex::default())))
            .clone();
        let mut ri = slot.lock().unwrap();
        ri.dirs = dirs;
        Self::rebuild_flat(&mut ri);
        ri.done = true;
        true
    }

    /// 写回 v2 磁盘缓存
    fn write_cache_v2(&self, key: &str, dirs: &HashMap<String, DirSnapshot>) {
        let cache = CacheV2 {
            dirs: dirs.values().cloned().collect(),
            indexed_at: Local::now().timestamp(),
        };
        let mut buf = Vec::with_capacity(64 * 1024);
        buf.extend_from_slice(CACHE_MAGIC);
        if bincode::serialize_into(&mut buf, &cache).is_ok() {
            let _ = fs::write(self.cache_file(key), buf);
        }
    }

    pub fn root_indexed(&self, root: &str) -> usize {
        let key = normalize_root(root);
        let idx = self.indexes.lock().unwrap();
        match idx.get(&key) {
            Some(slot) => {
                let ri = slot.lock().unwrap();
                ri.dirs.values().map(|s| s.entries.len()).sum()
            }
            None => 0,
        }
    }

    /// 扫描一个根目录。full=true 全量重建；full=false 增量重扫——
    /// 以现有快照为基线，仅重建 mtime 变化的目录，未变目录沿用旧快照。
    pub fn start_scan(&self, root: String, full: bool, app: tauri::AppHandle) {
        let key = normalize_root(&root);
        // 启动阶段该盘缓存尚在后台加载：跳过手动扫描，等加载完成的通知
        if self.loading.lock().unwrap().contains(&key) {
            return;
        }
        {
            let mut active = self.active.lock().unwrap();
            if active.contains(&key) {
                return;
            }
            active.insert(key.clone());
        }
        let this = Arc::clone(engine());
        std::thread::spawn(move || {
            let started = std::time::Instant::now();

            // 根 display 路径（"C:" -> "C:\"），与旧版 canonicalize 后的显示格式一致
            let root_display = if key.len() == 2 && key.as_bytes()[1] == b':' {
                format!("{}\\", key)
            } else {
                key.clone()
            };
            let root_abs = abs_of(&root_display);

            // 增量基线：目录 -> (mtime, 子目录列表)，轻量克隆自现有快照
            let baselines: Arc<HashMap<String, Baseline>> = if full {
                Arc::new(HashMap::new())
            } else {
                let idx = this.indexes.lock().unwrap();
                let slot = idx.get(&key).cloned();
                drop(idx);
                match slot {
                    Some(s) => {
                        let ri = s.lock().unwrap();
                        let mut m = HashMap::with_capacity(ri.dirs.len());
                        for (p, snap) in ri.dirs.iter() {
                            let subdirs = snap
                                .entries
                                .iter()
                                .filter(|e| e.is_dir)
                                .map(|e| e.path.clone())
                                .collect();
                            m.insert(p.clone(), Baseline { mtime_ms: snap.mtime_ms, subdirs });
                        }
                        Arc::new(m)
                    }
                    None => Arc::new(HashMap::new()),
                }
            };

            let (tx, rx) = mpsc::channel::<Vec<IncMsg>>();
            let cancel = Arc::new(AtomicBool::new(false));

            // 遍历线程：并行 worker BFS，产出 Visited / Snapshot 消息
            {
                let queue: Arc<Mutex<VecDeque<(String, String)>>> =
                    Arc::new(Mutex::new(VecDeque::new()));
                let queue_cv = Arc::new(Condvar::new());
                let idle = Arc::new(AtomicUsize::new(0));
                let all_idle = Arc::new(AtomicBool::new(false));

                queue
                    .lock()
                    .unwrap()
                    .push_back((root_abs.clone(), root_display.clone()));

                // CPU 优化：扫描是 I/O 密集型，占满全部核心会把 CPU 顶到 100%。
                // 取核心数一半、上限 8，吞吐基本不变，同时给界面与系统留出余量。
                let workers = std::thread::available_parallelism()
                    .map(|n| (n.get() / 2).max(2))
                    .unwrap_or(8)
                    .clamp(2, 8);

                let mut worker_handles = Vec::new();
                for _ in 0..workers {
                    let tx = tx.clone();
                    let queue = queue.clone();
                    let queue_cv = queue_cv.clone();
                    let idle = idle.clone();
                    let all_idle = all_idle.clone();
                    let baselines = baselines.clone();
                    worker_handles.push(std::thread::spawn(move || {
                        let now = Local::now().timestamp();
                        let mut batch: Vec<IncMsg> = Vec::with_capacity(64);
                        loop {
                            // 取一个目录；队列空且所有 worker 均空闲时退出
                            let item = {
                                let mut q = queue.lock().unwrap();
                                loop {
                                    if let Some(it) = q.pop_front() {
                                        break Some(it);
                                    }
                                    if all_idle.load(Ordering::Relaxed) {
                                        break None;
                                    }
                                    if idle.fetch_add(1, Ordering::Relaxed) + 1 >= workers {
                                        all_idle.store(true, Ordering::Relaxed);
                                        queue_cv.notify_all();
                                        idle.fetch_sub(1, Ordering::Relaxed);
                                        break None;
                                    }
                                    let (g, _t) = queue_cv
                                        .wait_timeout(q, std::time::Duration::from_millis(2))
                                        .unwrap();
                                    q = g;
                                    idle.fetch_sub(1, Ordering::Relaxed);
                                }
                            };
                            let Some((abs_dir, display_dir)) = item else {
                                break;
                            };

                            // 当前目录 mtime
                            let cur_mtime = dir_mtime_ms(&abs_dir);
                            let baseline = baselines.get(&display_dir).cloned();

                            match (cur_mtime, baseline) {
                                // 目录已消失 / 不可达：不发消息 -> 增量结束时从索引删除
                                (None, _) => {}
                                // 与基线一致：沿用旧快照，仅提取其子目录继续遍历（零枚举）
                                (Some(m), Some(b)) if b.mtime_ms == m => {
                                    batch.push(IncMsg::Visited(display_dir.clone()));
                                    for sub in b.subdirs.iter() {
                                        queue.lock().unwrap().push_back((abs_of(sub), sub.clone()));
                                    }
                                }
                                // 变化或新目录：重新枚举，重建快照
                                (Some(_m), _) => {
                                    if let Some((entries, subdirs)) =
                                        enumerate_dir(&abs_dir, &display_dir, now)
                                    {
                                        batch.push(IncMsg::Snapshot(DirSnapshot {
                                            path: display_dir.clone(),
                                            mtime_ms: cur_mtime.unwrap_or(0),
                                            entries,
                                        }));
                                        if !subdirs.is_empty() {
                                            let mut q = queue.lock().unwrap();
                                            q.extend(subdirs.into_iter());
                                            queue_cv.notify_all();
                                        }
                                    } else {
                                        // 枚举彻底失败：视为目录消失（不发送，由增量回收）
                                    }
                                }
                            }

                            if batch.len() >= 64 {
                                let _ = tx.send(std::mem::take(&mut batch));
                            }
                        }
                        if !batch.is_empty() {
                            let _ = tx.send(batch);
                        }
                    }));
                }
                for h in worker_handles {
                    let _ = h.join();
                }
                drop(tx);
            }

            // 收集并合并
            let mut visited: HashSet<String> = HashSet::new();
            let mut snaps: HashMap<String, DirSnapshot> = HashMap::new();
            for batch in rx {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                for msg in batch {
                    match msg {
                        IncMsg::Visited(p) => {
                            visited.insert(p);
                        }
                        IncMsg::Snapshot(s) => {
                            visited.insert(s.path.clone());
                            snaps.insert(s.path.clone(), s);
                        }
                    }
                }
            }
            let done = !cancel.load(Ordering::Relaxed);
            if !done {
                this.active.lock().unwrap().remove(&key);
                return;
            }

            // 写回索引：新快照覆盖；旧快照 visited 且未重建的沿用；未 visited 的删除
            {
                let mut idx = this.indexes.lock().unwrap();
                let slot = idx
                    .entry(key.clone())
                    .or_insert_with(|| Arc::new(Mutex::new(RootIndex::default())))
                    .clone();
                let mut ri = slot.lock().unwrap();
                if !full {
                    let old: Vec<(String, DirSnapshot)> = ri
                        .dirs
                        .iter()
                        .filter(|(p, _)| visited.contains(*p) && !snaps.contains_key(*p))
                        .map(|(p, s)| (p.clone(), s.clone()))
                        .collect();
                    ri.dirs = snaps;
                    for (p, s) in old {
                        ri.dirs.insert(p, s);
                    }
                } else {
                    ri.dirs = snaps;
                }
                Self::rebuild_flat(&mut ri);
                ri.done = true;
                ri.stats = None;
                let total: usize = ri.dirs.values().map(|s| s.entries.len()).sum();
                this.write_cache_v2(&key, &ri.dirs);
                drop(ri);
                let elapsed = started.elapsed().as_millis();
                this.active.lock().unwrap().remove(&key);
                let _ = app.emit(
                    "scan://progress",
                    ScanProgress {
                        root: key.clone(),
                        scanned: total,
                        done: true,
                        elapsed_ms: elapsed,
                    },
                );
                // 扫描完成后确保该盘根目录进入实时监听（监听为主、增量重扫兜底）
                this.ensure_watching(&key, &app);
            }
        });
    }

    /// 核心检索：并行过滤 + 排序 + 截断
    pub fn search(&self, opts: &SearchOptions) -> SearchResult {
        let t0 = std::time::Instant::now();
        let mut result = SearchResult {
            root: opts.root.clone(),
            ..Default::default()
        };
        let key = normalize_root(&opts.root);
        let slot = {
            let idx = self.indexes.lock().unwrap();
            idx.get(&key).cloned()
        };
        let Some(slot) = slot else {
            result.indexed = 0;
            return result;
        };
        // 读取前惰性同步监听事件：目录快照有新变更时这里重建一次（非每批事件都重建）
        let mut ri = slot.lock().unwrap();
        ri.dirty = false;
        let entries: Vec<&FileEntry> =
            ri.dirs.values().flat_map(|s| s.entries.iter()).collect();
        result.indexed = entries.len();
        if entries.is_empty() {
            return result;
        }

        let query = opts.query.trim().to_lowercase();
        let fuzzy = opts.fuzzy.unwrap_or(true);
        let re = if fuzzy && (query.contains('*') || query.contains('?')) {
            let pattern = query
                .replace('.', "\\.")
                .replace('*', ".*")
                .replace('?', ".");
            regex::RegexBuilder::new(&format!("^{}$", pattern))
                .case_insensitive(true)
                .build()
                .ok()
        } else {
            None
        };

        let include_hidden = opts.include_hidden.unwrap_or(false);
        let now = Local::now().timestamp();
        let kind = opts.kind.as_deref().unwrap_or("all");
        let category = opts.category.as_deref().unwrap_or("all").to_string();
        let size_class = opts.size_class.as_deref().unwrap_or("all").to_string();
        let time_class = opts.time_class.as_deref().unwrap_or("all").to_string();
        let ext = opts.ext.as_deref().unwrap_or("").to_lowercase();

        let mut matched: Vec<&FileEntry> = entries
            .into_par_iter()
            .filter(|e| {
                if !include_hidden && e.hidden {
                    return false;
                }
                if kind == "file" && e.is_dir {
                    return false;
                }
                if kind == "dir" && !e.is_dir {
                    return false;
                }
                if category != "all" && e.category_name() != category.as_str() {
                    return false;
                }
                if size_class != "all" && e.size_class_name() != size_class.as_str() {
                    return false;
                }
                if time_class != "all" && e.time_class_name(now) != time_class.as_str() {
                    return false;
                }
                if !ext.is_empty() && !e.ext().eq_ignore_ascii_case(ext.as_str()) {
                    return false;
                }
                if !query.is_empty() {
                    if let Some(re) = &re {
                        // 正则已 case_insensitive 构建，直接匹配
                        if !re.is_match(e.name()) {
                            return false;
                        }
                    } else {
                        // 空格分词：全部命中（零分配 ASCII 不敏感匹配）
                        for token in query.split_whitespace() {
                            if !contains_ascii_ci(e.name(), token) {
                                return false;
                            }
                        }
                    }
                }
                true
            })
            .collect();

        // 排序：只保证前 limit 项有序（部分选择排序），避免大结果集全量
        // O(n log n) 排序造成按键/切盘卡顿；无 limit 或不足 limit 时全排序。
        let sort_by = opts.sort_by.as_deref().unwrap_or("name");
        let desc = opts.sort_dir.as_deref().unwrap_or("asc") == "desc";
        let cmp = |a: &&FileEntry, b: &&FileEntry| {
            let ord = match sort_by {
                "size" => a.size.cmp(&b.size),
                "date" => a.modified.cmp(&b.modified),
                "ext" => a.ext().cmp(b.ext()),
                _ => cmp_ascii_ci(a.name(), b.name()),
            };
            if desc {
                ord.reverse()
            } else {
                ord
            }
        };
        let total = matched.len();
        let limit = opts.limit.unwrap_or(500).min(total);
        let truncated = total > limit;
        if limit > 0 && limit < total {
            // 仅需前 limit 个有序：partial select O(n)，再对前 limit 排序 O(limit log limit)
            matched.select_nth_unstable_by(limit, cmp);
            matched[..limit].sort_unstable_by(cmp);
            matched.truncate(limit);
        } else {
            matched.sort_unstable_by(cmp);
        }

        result.items = matched.iter().map(|e| e.to_out(now)).collect();
        result.total = total;
        result.truncated = truncated;
        result.elapsed_ms = t0.elapsed().as_millis();
        result
    }

    /// 分类统计（供前端侧栏徽章）
    pub fn stats(&self, root: &str) -> Option<SearchStats> {
        let key = normalize_root(root);
        let slot = {
            let idx = self.indexes.lock().unwrap();
            idx.get(&key).cloned()
        }?;
        let mut ri = slot.lock().unwrap();
        ri.dirty = false;
        if ri.dirs.is_empty() {
            return None;
        }
        // 缓存命中：索引未变更时避免重复全量遍历
        if let Some(ref cached) = ri.stats {
            return Some(cached.clone());
        }
        let now = Local::now().timestamp();
        let mut cat: HashMap<&'static str, (usize, u64)> = HashMap::new();
        let mut size: HashMap<&'static str, (usize, u64)> = HashMap::new();
        let mut time: HashMap<&'static str, (usize, u64)> = HashMap::new();
        let mut extm: HashMap<String, usize> = HashMap::new();
        let mut total_size: u64 = 0;
        let mut total_count: usize = 0;
        for snap in ri.dirs.values() {
            for e in snap.entries.iter() {
                total_count += 1;
                total_size += e.size;
                let c = cat.entry(e.category_name()).or_insert((0, 0));
                c.0 += 1;
                c.1 += e.size;
                let sz = size.entry(e.size_class_name()).or_insert((0, 0));
                sz.0 += 1;
                sz.1 += e.size;
                let t = time.entry(e.time_class_name(now)).or_insert((0, 0));
                t.0 += 1;
                t.1 += e.size;
                let ex = e.ext();
                if !ex.is_empty() {
                    *extm.entry(ex.to_string()).or_insert(0) += 1;
                }
            }
        }
        let to_v = |m: HashMap<&'static str, (usize, u64)>| -> Vec<CategoryCount> {
            let mut v: Vec<CategoryCount> = m
                .into_iter()
                .map(|(name, (count, size))| CategoryCount {
                    name: name.to_string(),
                    count,
                    size,
                })
                .collect();
            v.sort_by(|a, b| b.count.cmp(&a.count));
            v
        };
        let mut ext_groups: Vec<CategoryCount> = extm
            .into_iter()
            .map(|(name, count)| CategoryCount {
                name,
                count,
                size: 0,
            })
            .collect();
        ext_groups.sort_by(|a, b| b.count.cmp(&a.count));
        if ext_groups.len() > 12 {
            ext_groups.truncate(12);
        }
        let st = SearchStats {
            total: total_count,
            total_size,
            elapsed_ms: 0,
            categories: to_v(cat),
            size_classes: to_v(size),
            time_classes: to_v(time),
            ext_groups,
        };
        ri.stats = Some(st.clone());
        Some(st)
    }

    // ---------------- 实时监听（ReadDirectoryChangesW） ----------------

    /// 确保 root 根目录已被实时监听（幂等）：已有存活监听线程则直接返回。
    /// 由 start_scan 完成后、前端 ensure_watch 命令、启动加载缓存后调用。
    pub fn ensure_watching(&self, root: &str, app: &tauri::AppHandle) {
        let key = normalize_root(root);
        if key.is_empty() {
            return;
        }
        {
            let ws = self.watchers.lock().unwrap();
            if let Some(alive) = ws.get(&key) {
                if alive.load(Ordering::Relaxed) {
                    return; // 已有存活监听
                }
            }
        }
        let alive = Arc::new(AtomicBool::new(true));
        self.watchers.lock().unwrap().insert(key.clone(), alive.clone());
        let this = Arc::clone(engine());
        let app = app.clone();
        std::thread::spawn(move || this.watch_loop(key, alive, app));
    }

    /// 递归监听线程主循环：阻塞读取目录变更事件，整批应用后推送「索引已更新」。
    fn watch_loop(&self, key: String, alive: Arc<AtomicBool>, app: tauri::AppHandle) {
        let root_display = if key.len() == 2 && key.as_bytes()[1] == b':' {
            format!("{}\\", key)
        } else {
            key.clone()
        };
        let root_abs = abs_of(&root_display);
        let wide: Vec<u16> = root_abs.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            alive.store(false, Ordering::Relaxed);
            self.watchers.lock().unwrap().remove(&key);
            return;
        }
        let mut buf = vec![0u8; 65536];
        loop {
            let mut returned: u32 = 0;
            let ok = unsafe {
                ReadDirectoryChangesW(
                    handle,
                    buf.as_mut_ptr() as *mut std::ffi::c_void,
                    buf.len() as u32,
                    1, // bWatchSubtree = TRUE：递归监听整棵子树
                    FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME,
                    &mut returned,
                    std::ptr::null_mut(),
                    None,
                )
            };
            if ok == 0 {
                let err = unsafe { GetLastError() };
                // 变更事件溢出（一次性返回过多）：以增量重扫兜底后继续监听
                // （微软文档错误码为 1023；windows-sys 0.59 定义 1022，两者都判）
                if err == ERROR_NOTIFY_ENUM_DIR || err == 1023 {
                    let this = Arc::clone(engine());
                    this.start_scan(key.clone(), false, app.clone());
                    unsafe { Sleep(200) };
                    continue;
                }
                break; // 句柄失效 / 权限被拒 / 盘被移除：退出监听
            }
            if returned == 0 {
                continue;
            }
            // 解析变更事件链
            let mut changes: Vec<(String, u32)> = Vec::new();
            let mut off = 0usize;
            while off + std::mem::size_of::<FILE_NOTIFY_INFORMATION>() <= returned as usize {
                let info = unsafe { &*(buf.as_ptr().add(off) as *const FILE_NOTIFY_INFORMATION) };
                let action = info.Action; // FILE_ACTION = u32
                let name_len = (info.FileNameLength as usize) / 2;
                let name = String::from_utf16_lossy(unsafe {
                    std::slice::from_raw_parts(info.FileName.as_ptr(), name_len)
                });
                // FileName 是相对根目录的相对路径（递归监听时可能含子目录分隔符）
                let display = if root_display.ends_with('\\') {
                    format!("{}{}", root_display, name)
                } else {
                    format!("{}\\{}", root_display, name)
                };
                changes.push((display, action));
                if info.NextEntryOffset == 0 {
                    break;
                }
                off += info.NextEntryOffset as usize;
            }
            if !changes.is_empty() {
                self.apply_watch_changes(&key, changes, &app);
            }
        }
        unsafe { CloseHandle(handle) };
        alive.store(false, Ordering::Relaxed);
        self.watchers.lock().unwrap().remove(&key);
    }

    /// 将一批监听事件应用到内存索引：只重建受影响目录的快照。
    /// 扫描进行中或无索引时忽略本批（扫描将拿到最新全量结果）。
    fn apply_watch_changes(&self, key: &str, changes: Vec<(String, u32)>, app: &tauri::AppHandle) {
        // 扫描进行中：丢弃监听事件（扫描结果为准）
        if self.active.lock().unwrap().contains(key) {
            return;
        }
        let slot = {
            let idx = self.indexes.lock().unwrap();
            idx.get(key).cloned()
        };
        let Some(slot) = slot else { return };
        let mut ri = slot.lock().unwrap();
        if !ri.done {
            return; // 索引尚未完成（首扫进行中）
        }
        let now = Local::now().timestamp();

        let mut rebuild: HashSet<String> = HashSet::new();
        let mut removed: Vec<String> = Vec::new(); // 目录被删除：连同后代一起移除

        for (path, action) in changes {
            match action {
                FILE_ACTION_ADDED | FILE_ACTION_RENAMED_NEW_NAME => {
                    // 新增：父目录重建；若新增的本身就是目录 → 该目录也建快照
                    if let Some(p) = parent_of(&path) {
                        rebuild.insert(p);
                    }
                    if disk_is_dir(&path) {
                        rebuild.insert(path);
                    }
                }
                FILE_ACTION_REMOVED | FILE_ACTION_RENAMED_OLD_NAME => {
                    // 删除：若是目录快照 → 整树移除；否则父目录重建
                    if ri.dirs.contains_key(&path) {
                        removed.push(path.clone());
                    }
                    if let Some(p) = parent_of(&path) {
                        rebuild.insert(p);
                    }
                }
                _ => {
                    // MODIFIED 等：父目录重建
                    if let Some(p) = parent_of(&path) {
                        rebuild.insert(p);
                    }
                }
            }
        }

        // 1) 移除被删目录整棵子树
        for d in removed.iter() {
            let prefix = format!("{}\\", d);
            ri.dirs.retain(|k, _| !k.starts_with(&prefix));
        }
        // 2) 重建受影响目录快照（目录已消失 → 移除其快照及后代）
        for d in rebuild.iter() {
            Self::refresh_dir_snapshot(&mut ri.dirs, d, now);
        }
        // 3) 标脏（读取时惰性重建平铺视图）+ 失效统计 + 节流写盘 + 前端通知
        ri.dirty = true;
        ri.stats = None;
        let now_sec = Local::now().timestamp();
        {
            let mut last = self.last_cache_write.lock().unwrap();
            if now_sec - *last >= 3 {
                *last = now_sec;
                drop(last);
                self.write_cache_v2(key, &ri.dirs);
            }
        }
        drop(ri);
        let _ = app.emit("index://changed", IndexChanged { root: key.to_string() });
    }

    /// 用磁盘最新内容重建单个目录快照；目录已消失则移除其快照及后代
    fn refresh_dir_snapshot(dirs: &mut HashMap<String, DirSnapshot>, display: &str, now: i64) {
        let abs = abs_of(display);
        match dir_mtime_ms(&abs) {
            None => {
                let prefix = format!("{}\\", display);
                dirs.retain(|k, _| k != display && !k.starts_with(&prefix));
            }
            Some(mtime) => {
                if let Some((entries, _sub)) = enumerate_dir(&abs, display, now) {
                    dirs.insert(
                        display.to_string(),
                        DirSnapshot {
                            path: display.to_string(),
                            mtime_ms: mtime,
                            entries,
                        },
                    );
                } else {
                    let prefix = format!("{}\\", display);
                    dirs.retain(|k, _| k != display && !k.starts_with(&prefix));
                }
            }
        }
    }

    /// 面向全部已加载缓存盘启动监听（启动秒开 + 重启后监听即刻生效）
    pub fn watch_all_cached(&self, app: &tauri::AppHandle) {
        let dir = self.cache_dir.clone();
        if let Ok(rd) = fs::read_dir(&dir) {
            for de in rd.flatten() {
                let name = de.file_name().to_string_lossy().to_string();
                if let Some(hex) = name
                    .strip_prefix("index_")
                    .and_then(|s| s.strip_suffix(".bin"))
                {
                    if let Some(root) = decode_root(hex) {
                        self.ensure_watching(&root, app);
                    }
                }
            }
        }
    }
}

/// display 路径的父目录 display 路径；无父（根）返回 None
fn parent_of(p: &str) -> Option<String> {
    let i = p.rfind('\\')?;
    let par = &p[..i];
    if par.is_empty() {
        return None;
    }
    // 盘符根 "C:" → 父为 "C:\"（与 root_display 键一致）
    if par.len() == 2 && par.as_bytes()[1] == b':' {
        Some(format!("{}\\", par))
    } else {
        Some(par.to_string())
    }
}

/// 路径在磁盘上当前是否为目录
fn disk_is_dir(display: &str) -> bool {
    let abs = abs_of(display);
    let wide: Vec<u16> = abs.encode_utf16().chain(std::iter::once(0)).collect();
    let mut data: WIN32_FILE_ATTRIBUTE_DATA = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        GetFileAttributesExW(
            wide.as_ptr(),
            GetFileExInfoStandard,
            &mut data as *mut WIN32_FILE_ATTRIBUTE_DATA as *mut std::ffi::c_void,
        )
    };
    ok != 0 && data.dwFileAttributes & ATTR_DIRECTORY != 0
}

pub fn normalize_root(root: &str) -> String {
    let r = root.trim().trim_end_matches(['/', '\\']);
    if r.is_empty() {
        return String::new();
    }
    r.to_string()
}
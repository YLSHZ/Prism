//! 数据结构定义：搜索条目、分类、统计、选项
//!
//! 内存设计：索引内的 `FileEntry` 只保留 path + 元数据 + 两个分类字节。
//! name / ext 由 path 派生（避免每条目两份字符串），time_class 不落库
//! （基于扫描时刻会过期），改为查询时按 modified 实时计算。
//! 前端契约由 `OutEntry` 承担，字段名与取值保持不变。

use serde::{Deserialize, Serialize};

/// 类别名表（索引存 u8）
pub const CAT_NAMES: [&str; 10] = [
    "folder", "document", "image", "video", "audio", "code", "archive", "executable", "font",
    "other",
];
/// 尺寸档位名表
pub const SIZE_NAMES: [&str; 5] = ["tiny", "small", "medium", "large", "huge"];
/// 时间档位名表
pub const TIME_NAMES: [&str; 6] = [
    "today",
    "yesterday",
    "this_week",
    "this_month",
    "this_year",
    "older",
];

/// 分类扩展名表
const EXT_DOC: [&str; 15] = [
    "doc", "docx", "pdf", "txt", "md", "rtf", "odt", "xlsx", "xls", "csv", "pptx", "ppt", "epub",
    "wps", "pages",
];
const EXT_IMAGE: [&str; 16] = [
    "jpg", "jpeg", "png", "gif", "bmp", "webp", "svg", "ico", "heic", "heif", "raw", "psd", "ai",
    "tiff", "tif", "jfif",
];
const EXT_VIDEO: [&str; 14] = [
    "mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "ts", "mpeg", "mpg", "3gp", "rmvb",
    "f4v",
];
const EXT_AUDIO: [&str; 15] = [
    "mp3", "wav", "flac", "aac", "ogg", "m4a", "wma", "opus", "mid", "midi", "ac3", "amr", "ape",
    "aiff", "mka",
];
const EXT_CODE: [&str; 38] = [
    "rs", "py", "js", "ts", "tsx", "jsx", "go", "java", "c", "cpp", "h", "hpp", "cs", "php", "rb",
    "swift", "kt", "kts", "sh", "bat", "cmd", "ps1", "sql", "html", "htm", "css", "json", "xml",
    "yaml", "yml", "toml", "ini", "vue", "scss", "sass", "less", "lua", "dart",
];
const EXT_ARCHIVE: [&str; 15] = [
    "zip", "rar", "7z", "tar", "gz", "bz2", "xz", "zst", "iso", "tgz", "cab", "jar", "war", "apk",
    "ipa",
];
const EXT_EXEC: [&str; 9] = [
    "exe", "dll", "msi", "appx", "bin", "com", "sys", "scr", "vbs",
];
const EXT_FONT: [&str; 6] = ["ttf", "otf", "woff", "woff2", "eot", "fon"];

#[inline]
fn in_list(ext: &str, list: &[&str]) -> bool {
    list.iter().any(|x| ext.eq_ignore_ascii_case(x))
}

/// 扩展名 -> 类别索引（0 folder / 1 document / … / 9 other）
pub fn categorize_idx(ext: &str, is_dir: bool) -> u8 {
    if is_dir {
        return 0;
    }
    if ext.is_empty() {
        return 9;
    }
    if in_list(ext, &EXT_DOC) {
        1
    } else if in_list(ext, &EXT_IMAGE) {
        2
    } else if in_list(ext, &EXT_VIDEO) {
        3
    } else if in_list(ext, &EXT_AUDIO) {
        4
    } else if in_list(ext, &EXT_CODE) {
        5
    } else if in_list(ext, &EXT_ARCHIVE) {
        6
    } else if in_list(ext, &EXT_EXEC) {
        7
    } else if in_list(ext, &EXT_FONT) {
        8
    } else {
        9
    }
}

/// 扩展名 -> 类别名（兼容旧调用）
#[allow(dead_code)]
pub fn categorize(ext: &str, is_dir: bool) -> &'static str {
    CAT_NAMES[categorize_idx(ext, is_dir) as usize]
}

/// 尺寸档位索引
pub fn size_class_idx(size: u64) -> u8 {
    if size < 1024 {
        0
    } else if size < 1024 * 1024 {
        1
    } else if size < 100 * 1024 * 1024 {
        2
    } else if size < 1024 * 1024 * 1024 {
        3
    } else {
        4
    }
}

/// 尺寸档位名（兼容旧调用）
#[allow(dead_code)]
pub fn size_classify(size: u64) -> &'static str {
    SIZE_NAMES[size_class_idx(size) as usize]
}

/// 时间档位索引（相对 now，实时计算，不落库）
pub fn time_class_idx(modified: i64, now: i64) -> u8 {
    let d = (now - modified) / 86_400;
    if d <= 0 {
        0
    } else if d == 1 {
        1
    } else if d < 7 {
        2
    } else if d < 31 {
        3
    } else if d < 366 {
        4
    } else {
        5
    }
}

/// 时间档位名（兼容旧调用）
#[allow(dead_code)]
pub fn time_classify(modified: i64, now: i64) -> &'static str {
    TIME_NAMES[time_class_idx(modified, now) as usize]
}

/// 索引条目（紧凑）：只存路径 + 元数据 + 分类字节
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    pub modified: i64,
    pub is_dir: bool,
    pub hidden: bool,
    pub category: u8,
    pub size_class: u8,
}

impl FileEntry {
    /// 文件名（path 最后一段，零拷贝）
    #[inline]
    pub fn name(&self) -> &str {
        match self.path.rfind('\\') {
            Some(i) if i + 1 < self.path.len() => &self.path[i + 1..],
            _ if self.path.len() > 1 && self.path.ends_with('\\') => "",
            _ => &self.path,
        }
    }

    /// 扩展名（无点、保留原大小写，零拷贝）
    #[inline]
    pub fn ext(&self) -> &str {
        let n = self.name();
        match n.rfind('.') {
            Some(i) if i > 0 && i + 1 < n.len() => &n[i + 1..],
            _ => "",
        }
    }

    #[inline]
    pub fn category_name(&self) -> &'static str {
        CAT_NAMES[(self.category as usize).min(CAT_NAMES.len() - 1)]
    }

    #[inline]
    pub fn size_class_name(&self) -> &'static str {
        SIZE_NAMES[(self.size_class as usize).min(SIZE_NAMES.len() - 1)]
    }

    #[inline]
    pub fn time_class_name(&self, now: i64) -> &'static str {
        TIME_NAMES[time_class_idx(self.modified, now) as usize]
    }

    /// 转前端契约结构（字段名、取值与旧版一致）
    pub fn to_out(&self, now: i64) -> OutEntry {
        OutEntry {
            path: self.path.clone(),
            name: self.name().to_string(),
            ext: self.ext().to_string(),
            size: self.size,
            modified: self.modified,
            is_dir: self.is_dir,
            category: self.category_name(),
            size_class: self.size_class_name(),
            time_class: self.time_class_name(now),
            hidden: self.hidden,
        }
    }
}

/// 前端输出条目（仅命中项，数量受 limit 约束）
#[derive(Serialize, Clone, Debug, Default)]
pub struct OutEntry {
    pub path: String,
    pub name: String,
    pub ext: String,
    pub size: u64,
    pub modified: i64,
    pub is_dir: bool,
    pub category: &'static str,
    pub size_class: &'static str,
    pub time_class: &'static str,
    pub hidden: bool,
}

/// 某个分类维度的计数（前端画统计条）
#[derive(Serialize, Clone, Debug, Default)]
pub struct CategoryCount {
    pub name: String,
    pub count: usize,
    pub size: u64,
}

/// 搜索统计汇总
#[derive(Serialize, Clone, Debug, Default)]
pub struct SearchStats {
    pub total: usize,
    pub total_size: u64,
    pub elapsed_ms: u128,
    pub categories: Vec<CategoryCount>,
    pub size_classes: Vec<CategoryCount>,
    pub time_classes: Vec<CategoryCount>,
    pub ext_groups: Vec<CategoryCount>,
}

/// 搜索选项（来自前端）
#[derive(Deserialize, Clone, Debug, Default)]
pub struct SearchOptions {
    pub query: String,
    pub root: String,
    pub category: Option<String>,
    pub size_class: Option<String>,
    pub time_class: Option<String>,
    pub ext: Option<String>,
    pub kind: Option<String>,
    pub sort_by: Option<String>,
    pub sort_dir: Option<String>,
    pub limit: Option<usize>,
    pub include_hidden: Option<bool>,
    pub fuzzy: Option<bool>,
}

/// 搜索结果（items 为前端契约结构）
#[derive(Serialize, Clone, Debug, Default)]
pub struct SearchResult {
    pub items: Vec<OutEntry>,
    pub total: usize,
    pub elapsed_ms: u128,
    pub truncated: bool,
    pub root: String,
    pub indexed: usize,
}

/// 扫描进度（事件负载）
#[derive(Serialize, Clone, Debug)]
pub struct ScanProgress {
    pub root: String,
    pub scanned: usize,
    pub done: bool,
    pub elapsed_ms: u128,
}

/// 索引实时更新（事件负载，前端据此刷新当前盘结果）
#[derive(Serialize, Clone, Debug)]
pub struct IndexChanged {
    pub root: String,
}

/// 目录快照：索引以目录为单位组织，增量重扫按目录 mtime 基线比对。
/// entries 仅包含该目录的直接子项（含子目录条目本身，不含递归后代）。
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DirSnapshot {
    /// 目录显示路径（无 \\?\ 前缀、无尾部反斜杠），同时作为快照键
    pub path: String,
    /// 目录最后写入时间（unix 毫秒），作为增量比对基线；0 表示未知
    pub mtime_ms: i64,
    pub entries: Vec<FileEntry>,
}

/// 磁盘缓存：目录快照集合 + 索引生成时间
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CacheV2 {
    pub dirs: Vec<DirSnapshot>,
    /// 索引生成时间（unix 秒）
    pub indexed_at: i64,
}

/// 磁驱动器
#[derive(Serialize, Clone, Debug)]
pub struct DriveInfo {
    pub letter: String,
    pub label: String,
}
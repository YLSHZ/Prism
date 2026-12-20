//! 数据结构定义：搜索条目、分类、统计、选项

use serde::{Deserialize, Serialize};

/// 文件/文件夹条目（索引与搜索结果共用）
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct FileEntry {
    pub path: String,
    pub name: String,
    pub ext: String,
    pub size: u64,
    pub modified: i64,
    pub is_dir: bool,
    pub category: String,
    pub size_class: String,
    pub time_class: String,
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

/// 搜索结果
#[derive(Serialize, Clone, Debug, Default)]
pub struct SearchResult {
    pub items: Vec<FileEntry>,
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
    /// 目录最后写入时间（unix 毫秒），作为增量比对基线；0 表示未知（v1 升级缓存）
    pub mtime_ms: i64,
    pub entries: Vec<FileEntry>,
}

/// v2 磁盘缓存：目录快照集合 + 索引生成时间
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CacheV2 {
    pub dirs: Vec<DirSnapshot>,
    /// 索引生成时间（unix 秒），供缓存新鲜度判断
    pub indexed_at: i64,
}

/// 磁驱动器
#[derive(Serialize, Clone, Debug)]
pub struct DriveInfo {
    pub letter: String,
    pub label: String,
}

/// 扩展名 -> 类型分类
pub fn categorize(ext: &str, is_dir: bool) -> &'static str {
    if is_dir {
        return "folder";
    }
    let e = ext.to_ascii_lowercase();
    match e.as_str() {
        "doc" | "docx" | "pdf" | "txt" | "md" | "rtf" | "odt" | "xlsx" | "xls" | "csv" | "pptx"
        | "ppt" | "epub" | "wps" | "pages" | "numbers" | "key" => "document",
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "svg" | "ico" | "heic" | "heif"
        | "raw" | "psd" | "ai" | "tiff" | "tif" | "jfif" | "avif" => "image",
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "ts" | "mpeg" | "mpg"
        | "3gp" | "rmvb" | "f4v" => "video",
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "wma" | "opus" | "mid" | "midi"
        | "ac3" | "amr" | "ape" => "audio",
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "go" | "java" | "c" | "cpp" | "h" | "hpp"
        | "cs" | "php" | "rb" | "swift" | "kt" | "kts" | "sh" | "bat" | "cmd" | "ps1" | "sql"
        | "html" | "htm" | "css" | "json" | "xml" | "yaml" | "yml" | "toml" | "ini" | "vue"
        | "scss" | "sass" | "less" | "lua" | "r" | "dart" | "m" | "mm" | "pl" | "ex" | "exs"
        | "zig" | "v" | "jl" | "hs" => "code",
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "iso" | "tgz" | "cab"
        | "jar" | "war" | "apk" | "ipa" | "deb" | "rpm" => "archive",
        "exe" | "dll" | "msi" | "appx" | "bin" | "com" | "sys" | "scr" | "vbs" => "executable",
        "ttf" | "otf" | "woff" | "woff2" | "eot" | "fon" => "font",
        "" => "none",
        _ => "other",
    }
}

/// 尺寸分类
pub fn size_classify(size: u64) -> &'static str {
    if size < 1024 {
        "tiny"
    } else if size < 1024 * 1024 {
        "small"
    } else if size < 100 * 1024 * 1024 {
        "medium"
    } else if size < 1024 * 1024 * 1024 {
        "large"
    } else {
        "huge"
    }
}

/// 时间分类（基于 unix 秒）
pub fn time_classify(modified: i64, now: i64) -> &'static str {
    let secs_per_day = 86_400i64;
    let days_diff = (now - modified) / secs_per_day;
    if days_diff < 0 {
        "today"
    } else if days_diff == 0 {
        "today"
    } else if days_diff == 1 {
        "yesterday"
    } else if days_diff < 7 {
        "this_week"
    } else if days_diff < 31 {
        "this_month"
    } else if days_diff < 366 {
        "this_year"
    } else {
        "older"
    }
}
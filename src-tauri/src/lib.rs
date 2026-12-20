//! Prism 主入口与 Tauri 命令层

mod search;
mod types;

use search::{engine, init_engine, load_all_caches};
use serde::Serialize;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tauri::Manager;
use types::*;

/// 结果包装
#[derive(Serialize)]
struct OkResp {
    ok: bool,
    msg: String,
}

fn ok() -> OkResp {
    OkResp {
        ok: true,
        msg: String::new(),
    }
}

fn err_msg(msg: &str) -> OkResp {
    OkResp {
        ok: false,
        msg: msg.to_string(),
    }
}

// ---------------- 搜索相关 ----------------

#[tauri::command]
fn search_files(opts: SearchOptions) -> SearchResult {
    engine().search(&opts)
}

#[tauri::command]
fn start_scan(root: String, full: bool, window: tauri::Window) {
    engine().start_scan(root, full, window.app_handle().clone());
}

#[tauri::command]
fn scan_stats(root: String) -> Option<SearchStats> {
    engine().stats(&root)
}

#[tauri::command]
fn root_indexed(root: String) -> usize {
    engine().root_indexed(&root)
}

#[tauri::command]
fn cache_loading(root: String) -> bool {
    search::cache_loading(&root)
}

#[tauri::command]
fn get_drives() -> Vec<DriveInfo> {
    let mut out = Vec::new();
    for c in b'A'..=b'Z' {
        let letter = (c as char).to_string();
        let p = format!("{}:\\", letter);
        if PathBuf::from(&p).exists() {
            out.push(DriveInfo {
                letter: letter.clone(),
                label: volume_label(&p),
            });
        }
    }
    out
}

fn volume_label(path: &str) -> String {
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW;
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut label = [0u16; 261];
    let mut sys = [0u16; 261];
    let mut sn: u32 = 0;
    let mut maxlen: u32 = 0;
    let mut flags: u32 = 0;
    let ok = unsafe {
        GetVolumeInformationW(
            wide.as_ptr(),
            label.as_mut_ptr(),
            260,
            &mut sn,
            &mut maxlen,
            &mut flags,
            sys.as_mut_ptr(),
            260,
        )
    };
    if ok == 0 {
        return String::new();
    }
    let end = label.iter().position(|&c| c == 0).unwrap_or(0);
    String::from_utf16_lossy(&label[..end])
}

// ---------------- 文件操作 ----------------

#[tauri::command]
fn open_file(path: String) -> OkResp {
    match Command::new("explorer.exe").arg(&path).spawn() {
        Ok(_) => ok(),
        Err(e) => err_msg(&format!("打开失败: {}", e)),
    }
}

#[tauri::command]
fn reveal_in_explorer(path: String) -> OkResp {
    match Command::new("explorer.exe")
        .arg("/select,")
        .arg(&path)
        .spawn()
    {
        Ok(_) => ok(),
        Err(e) => err_msg(&format!("定位失败: {}", e)),
    }
}

#[tauri::command]
fn copy_paths(paths: Vec<String>) -> OkResp {
    let text = paths.join("\n");
    let mut child = match Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", "$input | Set-Clipboard"])
        .stdin(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return err_msg(&format!("剪贴板失败: {}", e)),
    };
    if let Some(stdin) = child.stdin.as_mut() {
        let _ = stdin.write_all(text.as_bytes());
    }
    match child.wait() {
        Ok(status) if status.success() => ok(),
        Ok(_) => err_msg("剪贴板写入失败"),
        Err(e) => err_msg(&format!("剪贴板失败: {}", e)),
    }
}

// ---------------- 收藏夹 ----------------
// 文件路径由后端统一指向 exe 同目录（data_root_dir），dir 参数仅为前端兼容保留

#[tauri::command]
fn favorite_list(_dir: String) -> Vec<String> {
    load_json(&favorites_path()).unwrap_or_default()
}

#[tauri::command]
fn favorite_add(_dir: String, path: String) -> Vec<String> {
    let mut list = load_json(&favorites_path()).unwrap_or_default();
    if !list.contains(&path) {
        list.insert(0, path);
        if list.len() > 200 {
            list.truncate(200);
        }
        let _ = save_json(&favorites_path(), &list);
    }
    list
}

#[tauri::command]
fn favorite_remove(_dir: String, path: String) -> Vec<String> {
    let mut list = load_json(&favorites_path()).unwrap_or_default();
    list.retain(|p| p != &path);
    let _ = save_json(&favorites_path(), &list);
    list
}

// ---------------- 搜索历史 ----------------

#[tauri::command]
fn history_list(_dir: String) -> Vec<String> {
    load_json(&history_path()).unwrap_or_default()
}

#[tauri::command]
fn history_add(_dir: String, query: String) -> Vec<String> {
    let q = query.trim().to_string();
    if q.is_empty() {
        return load_json(&history_path()).unwrap_or_default();
    }
    let mut list = load_json(&history_path()).unwrap_or_default();
    list.retain(|h| h != &q);
    list.insert(0, q);
    if list.len() > 20 {
        list.truncate(20);
    }
    let _ = save_json(&history_path(), &list);
    list
}

#[tauri::command]
fn history_remove(_dir: String, query: String) -> Vec<String> {
    let q = query.trim().to_string();
    let mut list = load_json(&history_path()).unwrap_or_default();
    list.retain(|h| h != &q);
    let _ = save_json(&history_path(), &list);
    list
}

#[tauri::command]
fn history_clear(_dir: String) -> Vec<String> {
    let empty: Vec<String> = Vec::new();
    let _ = save_json(&history_path(), &empty);
    empty
}

fn load_json(path: &str) -> Option<Vec<String>> {
    let data = fs::read_to_string(path).ok()?;
    serde_json::from_str(&data).ok()
}

fn save_json(path: &str, list: &[String]) -> std::io::Result<()> {
    let data = serde_json::to_string_pretty(list).unwrap_or_default();
    fs::write(path, data)
}

/// 数据文件根目录：优先 exe 所在目录（安装目录内，可随安装包整体迁移）；
/// 定位不到 exe 时回退 AppData（早期版本的存储位置，兼容受限运行环境）。
fn data_root_dir() -> PathBuf {
    if let Some(p) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
    {
        return p;
    }
    std::env::var_os("APPDATA")
        .map(|v| PathBuf::from(v).join("io.github.ylshz.prism"))
        .unwrap_or_else(|| std::env::temp_dir().join("prism"))
}

fn favorites_path() -> String {
    data_root_dir().join("favorites.json").to_string_lossy().into_owned()
}

fn history_path() -> String {
    data_root_dir().join("history.json").to_string_lossy().into_owned()
}

/// 单个数据文件从旧位置一次性迁移到新位置：源存在且目标不存在时复制，不覆盖。
fn migrate_file(src: &PathBuf, dst: &PathBuf) {
    if src.is_file() && !dst.exists() {
        let _ = fs::copy(src, dst);
    }
}

/// 索引缓存从旧位置（AppData，仅早期版本使用）一次性迁移到 exe 同目录，
/// 避免升级后首次启动重新索引。仅当目标位置无缓存文件时才复制。
fn migrate_cache(src: &PathBuf, dst: &PathBuf) {
    if !src.is_dir() {
        return;
    }
    let _ = fs::create_dir_all(dst);
    for de in fs::read_dir(src).into_iter().flatten() {
        let Ok(de) = de else { continue };
        let Some(name) = de.file_name().to_str().map(String::from) else {
            continue;
        };
        if name.starts_with("index_") && name.ends_with(".bin") {
            let target = dst.join(&name);
            if !target.exists() {
                let _ = fs::copy(de.path(), target);
            }
        }
    }
}

// ---------------- 入口 ----------------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("prism"));
            let _ = fs::create_dir_all(&data_dir);
            // 索引缓存与 exe 同目录（安装目录内），可随安装包整体迁移；
            // 定位不到 exe 时回退到 AppData
            let legacy_cache = data_dir.join("index-cache");
            let exe_dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()));
            let cache_dir = exe_dir
                .clone()
                .unwrap_or_else(|| data_dir.clone())
                .join("index-cache");
            migrate_cache(&legacy_cache, &cache_dir);
            // 收藏/历史从旧位置（AppData）一次性迁移到 exe 同目录
            if let Some(ed) = &exe_dir {
                migrate_file(
                    &data_dir.join("favorites.json"),
                    &ed.join("favorites.json"),
                );
                migrate_file(&data_dir.join("history.json"), &ed.join("history.json"));
            }
            init_engine(cache_dir);
            // 缓存加载/实时监听/过期刷新全部放到后台线程，避免阻塞 UI 主线程，
            // 否则启动时要同步反序列化数百 MB 缓存导致页面未响应。
            load_all_caches(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            search_files,
            start_scan,
            scan_stats,
            root_indexed,
            cache_loading,
            get_drives,
            open_file,
            reveal_in_explorer,
            copy_paths,
            favorite_list,
            favorite_add,
            favorite_remove,
            history_list,
            history_add,
            history_remove,
            history_clear,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
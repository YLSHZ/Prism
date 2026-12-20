//! Prism 主入口与 Tauri 命令层

mod search;
mod types;

use search::{engine, init_engine, load_all_caches};
use serde::Serialize;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, WindowEvent};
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

// ---------------- 用户设置（持久化） ----------------

fn settings_path() -> PathBuf {
    data_root_dir().join("settings.json")
}

fn read_settings() -> serde_json::Value {
    fs::read_to_string(settings_path())
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .unwrap_or_else(|| serde_json::json!({}))
}

fn write_settings(v: &serde_json::Value) {
    if let Ok(s) = serde_json::to_string_pretty(v) {
        let _ = fs::write(settings_path(), s);
    }
}

fn settings_bool(key: &str, default: bool) -> bool {
    read_settings()
        .get(key)
        .and_then(|v| v.as_bool())
        .unwrap_or(default)
}

fn settings_set(key: &str, val: serde_json::Value) {
    let mut v = read_settings();
    if !v.is_object() {
        v = serde_json::json!({});
    }
    if let Some(o) = v.as_object_mut() {
        o.insert(key.to_string(), val);
    }
    write_settings(&v);
}

// ---------------- 任务栏搜索框 ----------------

const SEARCHBOX_LABEL: &str = "searchbox";
/// 灵动岛距屏幕顶部的留白（逻辑像素）
const SEARCHBOX_TOP_MARGIN: f64 = 8.0;

/// 强制不进任务栏：清除 WS_EX_APPWINDOW、加 WS_EX_TOOLWINDOW。
/// 仅靠 skip_taskbar 在窗口未响应恢复/重映射后可能重新出现任务栏图标。
#[cfg(windows)]
fn hide_from_taskbar(w: &tauri::WebviewWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };
    if let Ok(hwnd) = w.hwnd() {
        let h = hwnd.0 as *mut core::ffi::c_void;
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            let want = (ex | WS_EX_TOOLWINDOW as isize) & !(WS_EX_APPWINDOW as isize);
            if want != ex {
                SetWindowLongPtrW(h, GWL_EXSTYLE, want);
            }
            // 让扩展样式立即生效，避免被后续显示/尺寸变更覆盖后仍被任务栏收录
            SetWindowPos(
                h,
                core::ptr::null_mut(),
                0, 0, 0, 0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

#[cfg(not(windows))]
fn hide_from_taskbar(_w: &tauri::WebviewWindow) {}

/// 把搜索框摆到当前显示器顶部居中（灵动岛位置）
fn place_searchbox(w: &tauri::WebviewWindow) {
    let Ok(Some(monitor)) = w.current_monitor() else {
        return;
    };
    let Ok(size) = w.outer_size() else { return };
    let scale = monitor.scale_factor();
    let area = monitor.position();
    let msize = monitor.size();
    let x = area.x + (msize.width as i32 - size.width as i32) / 2;
    let y = area.y + (SEARCHBOX_TOP_MARGIN * scale) as i32;
    // 工具窗口样式：不进任务栏（窗口未响应恢复后也不应出现任务栏图标）
    let _ = w.set_skip_taskbar(true);
    hide_from_taskbar(w);
    let _ = w.set_position(tauri::PhysicalPosition::new(x, y));
}

/// 调整搜索框窗口尺寸：顶边固定、水平居中，结果面板向下展开
#[tauri::command]
fn set_searchbox_size(win: tauri::WebviewWindow, width: f64, height: f64) {
    let Ok(Some(monitor)) = win.current_monitor() else { return };
    let scale = monitor.scale_factor();
    let area = monitor.position();
    let msize = monitor.size();
    let w = (width.max(120.0) * scale).round() as u32;
    let h = (height.max(28.0) * scale).round() as u32;
    let x = area.x + (msize.width as i32 - w as i32) / 2;
    let y = area.y + (SEARCHBOX_TOP_MARGIN * scale) as i32;
    // 尺寸变化后重申不进任务栏
    let _ = win.set_skip_taskbar(true);
    hide_from_taskbar(&win);
    let _ = win.set_size(tauri::PhysicalSize::new(w, h));
    let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
}

/// 手动拖动搜索框（透明置顶的 layered 窗口上用系统 HTCAPTION 拖动不稳定）
#[tauri::command]
fn move_searchbox(win: tauri::WebviewWindow, dx: f64, dy: f64) {
    let Ok(pos) = win.outer_position() else { return };
    let scale = win.scale_factor().unwrap_or(1.0);
    let nx = pos.x + (dx * scale).round() as i32;
    let ny = pos.y + (dy * scale).round() as i32;
    let _ = win.set_position(tauri::PhysicalPosition::new(nx, ny));
}

#[tauri::command]
fn get_searchbox_enabled() -> bool {
    settings_bool("searchbox_enabled", true)
}

#[tauri::command]
fn set_searchbox_enabled(app: tauri::AppHandle, enabled: bool) {
    settings_set("searchbox_enabled", serde_json::Value::Bool(enabled));
    if let Some(w) = app.get_webview_window(SEARCHBOX_LABEL) {
        if enabled {
            place_searchbox(&w);
            let _ = w.set_skip_taskbar(true);
            hide_from_taskbar(&w);
            let _ = w.show();
            hide_from_taskbar(&w);
        } else {
            let _ = w.hide();
        }
    }
}

#[tauri::command]
fn get_searchbox_root() -> String {
    read_settings()
        .get("searchbox_root")
        .and_then(|v| v.as_str())
        .map(String::from)
        .unwrap_or_default()
}

#[tauri::command]
fn set_searchbox_root(root: String) {
    settings_set("searchbox_root", serde_json::Value::String(root));
}

// ---------------- 系统托盘 ----------------

/// 显示并聚焦主窗口（托盘“显示主页面”、托盘图标左键共用）。
fn show_main_window(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// 创建常驻托盘图标与右键菜单：显示主页面 / 退出软件。
fn init_tray(app: &tauri::App) -> tauri::Result<()> {
    let show_item = MenuItem::with_id(app, "show", "显示主页面", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "退出软件", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show_item, &quit_item])?;

    let mut builder = TrayIconBuilder::with_id("prism-tray")
        .tooltip("Prism 液态玻璃文件搜索")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            // 完全退出：直接结束进程，不再走窗口关闭拦截
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            // 左键单击托盘图标 = 显示主页面
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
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
            // 托盘常驻：关闭窗口只是隐藏，需从托盘菜单重新打开或退出
            init_tray(app)?;
            // 任务栏搜索框：跟随上次设置（默认开启），托盘运行期间保持显示
            if settings_bool("searchbox_enabled", true) {
                if let Some(w) = app.get_webview_window(SEARCHBOX_LABEL) {
                    place_searchbox(&w);
                    let _ = w.show();
                    // show 会重算窗口样式，显示后再设一次工具窗口样式
                    hide_from_taskbar(&w);
                }
            }
            // 启动时把焦点留在主窗口，避免搜索框抢焦点
            if let Some(m) = app.get_webview_window("main") {
                let _ = m.set_focus();
            }
            Ok(())
        })
        // 右上角关闭（含 Alt+F4、Ctrl+W）不退出进程，只隐藏窗口到托盘
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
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
            set_searchbox_size,
            move_searchbox,
            get_searchbox_enabled,
            set_searchbox_enabled,
            get_searchbox_root,
            set_searchbox_root,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
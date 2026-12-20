// Windows 下无论 debug 还是 release 均使用 GUI 子系统，避免启动时弹出黑色控制台窗口
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    prism::run()
}
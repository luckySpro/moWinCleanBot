//! 墨小净提权助手入口。
//!
//! 由界面通过 UAC（runas）启动：
//! `mowin-helper.exe --pipe <管道名> --token <一次性令牌> --parent <界面 PID> --app-version <版本>`
//! 只接受来自父进程的单个管道连接；父进程退出时助手随之退出。

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    mowin_helper::pipe::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("mowin-helper 只能在 Windows 上运行");
    std::process::exit(1);
}

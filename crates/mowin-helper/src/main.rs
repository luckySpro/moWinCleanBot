//! 墨小净提权助手入口。
//!
//! 由界面通过 UAC（runas）启动：
//! `mowin-helper.exe --pipe <管道名> --token <一次性令牌> --parent <界面 PID> --app-version <版本>`
//! 只接受来自父进程的单个管道连接；父进程退出时助手随之退出。

#[cfg(windows)]
mod pipe;

/// 规则包与云端结果验签公钥：发行构建由 CI 通过环境变量注入正式公钥，开发构建使用开发密钥。
pub const PUBKEY: &str = match option_env!("MOWIN_RULEPACK_PUBKEY") {
    Some(k) => k,
    None => "KaNH/BvgyVCHBgWWcnSfnGgf51jJ92xkLJJmjSNrdPI=",
};

/// 内置规则包。
pub const BUILTIN_RULEPACK: &str = include_str!("../../../rules/builtin.dev.json");

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    pipe::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("mowin-helper 只能在 Windows 上运行");
    std::process::exit(1);
}

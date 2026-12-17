//! 墨小净 Windows 适配层。
//!
//! 解析类模块（[`lnk`]、[`hosts`]、[`tasks`]、[`browser`]）是纯 Rust，可在任何平台测试；
//! 调用 Windows API 的部分在 [`sys`]（仅 Windows 编译）。

pub mod browser;
pub mod cmdline;
pub mod hosts;
pub mod lnk;
pub mod tasks;

#[cfg(windows)]
pub mod sys;

/// 文件 SHA-256（小写十六进制）。
pub fn sha256_file(path: &std::path::Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

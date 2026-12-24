//! 计划任务：从 `%SystemRoot%\System32\Tasks` 读取 XML；修改通过系统自带的 schtasks.exe（固定路径 + 参数数组，不经过 shell）。

use crate::cmdline::system_target_of;
use crate::tasks::{decode, parse};
use mowin_core::model::{Finding, ItemKind};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn tasks_root() -> PathBuf {
    let sr = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    Path::new(&sr).join("System32").join("Tasks")
}

fn walk(dir: &Path, root: &Path, lookup: &dyn Fn(&str) -> Option<String>, out: &mut Vec<Finding>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, root, lookup, out);
            continue;
        }
        let Ok(bytes) = std::fs::read(&p) else {
            continue;
        };
        let Ok(info) = parse(&decode(&bytes)) else {
            continue;
        };
        let rel = p
            .strip_prefix(root)
            .map(|r| format!(r"\{}", r.to_string_lossy()))
            .unwrap_or_default();
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let mut f = Finding::new(ItemKind::ScheduledTask, rel, name);
        if let Some(cmd) = &info.command {
            let full = match &info.arguments {
                Some(a) => format!("\"{cmd}\" {a}"),
                None => format!("\"{cmd}\""),
            };
            f.target = system_target_of(&full, lookup);
            f.command_line = Some(full);
        }
        f.extra.insert("trigger".into(), info.trigger.clone());
        f.extra.insert("enabled".into(), info.enabled.to_string());
        f.extra.insert("hidden".into(), info.hidden.to_string());
        if let Some(a) = info.author {
            f.extra.insert("author".into(), a);
        }
        out.push(f);
    }
}

pub fn scan(lookup: &dyn Fn(&str) -> Option<String>) -> Vec<Finding> {
    let root = tasks_root();
    let mut out = vec![];
    walk(&root, &root, lookup, &mut out);
    out
}

/// 读取任务 XML 原文（撤销删除时用它重新创建）。
pub fn read_xml(task_path: &str) -> std::io::Result<Vec<u8>> {
    std::fs::read(tasks_root().join(task_path.trim_start_matches('\\')))
}

fn schtasks(args: &[&str]) -> std::io::Result<()> {
    let sr = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let exe = Path::new(&sr).join("System32").join("schtasks.exe");
    let out = Command::new(exe).args(args).output()?;
    if out.status.success() {
        Ok(())
    } else {
        // 中文系统上 schtasks 输出的是 GBK，按 UTF-8 解不出来时只给退出码，不显示乱码
        Err(std::io::Error::other(
            match std::str::from_utf8(&out.stderr) {
                Ok(s) if !s.trim().is_empty() => s.trim().to_string(),
                _ => format!("schtasks 执行失败（退出码 {:?}）", out.status.code()),
            },
        ))
    }
}

pub fn disable(path: &str) -> std::io::Result<()> {
    schtasks(&["/Change", "/TN", path, "/Disable"])
}
pub fn enable(path: &str) -> std::io::Result<()> {
    schtasks(&["/Change", "/TN", path, "/Enable"])
}
pub fn delete(path: &str) -> std::io::Result<()> {
    schtasks(&["/Delete", "/TN", path, "/F"])
}
/// 用备份的 XML 重新创建任务。
pub fn recreate(path: &str, xml_file: &Path) -> std::io::Result<()> {
    schtasks(&[
        "/Create",
        "/TN",
        path,
        "/XML",
        &xml_file.to_string_lossy(),
        "/F",
    ])
}

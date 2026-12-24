//! 全量扫描：把各个位置的发现项汇总，并补全签名与哈希。

use super::{env_lookup, process, registry, services, signature, tasks};
use crate::{browser, hosts, lnk};
use mowin_core::boost::ProcFacts;
use mowin_core::model::{Finding, ItemKind, Signature};
use mowin_core::normalize::PathEnv;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// 扫描进度回调：(阶段名, 已发现数量)。
pub type Progress<'a> = &'a dyn Fn(&str, usize);

/// 采集急救提速所需的进程事实。
pub fn process_facts(sig: &mut SigCache) -> Vec<ProcFacts> {
    let procs = process::list().unwrap_or_default();
    let visible = process::pids_with_visible_windows();
    let services_pid = procs
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case("services.exe"))
        .map(|p| p.pid);
    procs
        .iter()
        .map(|p| ProcFacts {
            pid: p.pid,
            name: p.name.clone(),
            signature: p
                .path
                .as_deref()
                .map(|x| sig.signature(x))
                .unwrap_or_default(),
            path: p.path.clone(),
            has_visible_window: visible.contains(&p.pid),
            is_service: Some(p.ppid) == services_pid,
            cpu: None,
        })
        .collect()
}

/// 签名与哈希缓存（按小写路径）。
#[derive(Default)]
pub struct SigCache {
    sigs: HashMap<String, Signature>,
    hashes: HashMap<String, Option<String>>,
}

impl SigCache {
    /// 只验签名。急救提速用这个，不必为每个进程读完整个文件算哈希。
    pub fn signature(&mut self, path: &str) -> Signature {
        self.sigs
            .entry(path.to_lowercase())
            .or_insert_with(|| signature::verify(Path::new(path)))
            .clone()
    }

    pub fn get(&mut self, path: &str) -> (Signature, Option<String>) {
        let hash = self
            .hashes
            .entry(path.to_lowercase())
            .or_insert_with(|| crate::sha256_file(Path::new(path)).ok())
            .clone();
        (self.signature(path), hash)
    }
}

fn startup_folders(env: &PathEnv) -> Vec<Finding> {
    let dirs = [
        PathBuf::from(&env.app_data).join(r"Microsoft\Windows\Start Menu\Programs\Startup"),
        PathBuf::from(&env.program_data).join(r"Microsoft\Windows\Start Menu\Programs\StartUp"),
    ];
    let mut out = vec![];
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let mut f = Finding::new(ItemKind::StartupFolder, p.to_string_lossy(), &name);
            f.target = Some(p.to_string_lossy().to_string());
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
                if let Ok(l) = std::fs::read(&p)
                    .map_err(|_| ())
                    .and_then(|b| lnk::parse(&b).map_err(|_| ()))
                {
                    f.target = l.local_base_path.clone().or(f.target);
                    f.command_line = l.arguments.clone();
                }
            }
            out.push(f);
        }
    }
    out
}

const BROWSER_EXES: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "360se.exe",
    "360chrome.exe",
    "qqbrowser.exe",
    "sogouexplorer.exe",
    "2345explorer.exe",
    "brave.exe",
    "opera.exe",
    "iexplore.exe",
];

fn shortcuts(env: &PathEnv) -> Vec<Finding> {
    let dirs = [
        PathBuf::from(&env.user_profile).join("Desktop"),
        PathBuf::from(r"C:\Users\Public\Desktop"),
        PathBuf::from(&env.app_data).join(r"Microsoft\Windows\Start Menu\Programs"),
        PathBuf::from(&env.program_data).join(r"Microsoft\Windows\Start Menu\Programs"),
        PathBuf::from(&env.app_data)
            .join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"),
    ];
    let mut out = vec![];
    let mut stack: Vec<(PathBuf, u8)> = dirs.into_iter().map(|d| (d, 0)).collect();
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && depth < 3 {
                stack.push((p, depth + 1));
                continue;
            }
            if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
                continue;
            }
            let Ok(bytes) = std::fs::read(&p) else {
                continue;
            };
            let Ok(l) = lnk::parse(&bytes) else { continue };
            let target = l
                .local_base_path
                .clone()
                .or(l.relative_path.clone())
                .unwrap_or_default();
            let exe = target
                .rsplit('\\')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            let Some(url) = l.arguments.as_deref().and_then(lnk::appended_url) else {
                continue;
            };
            if !BROWSER_EXES.contains(&exe.as_str()) {
                continue;
            }
            let mut f = Finding::new(
                ItemKind::Shortcut,
                p.to_string_lossy(),
                p.file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default(),
            );
            f.target = Some(target);
            f.command_line = l.arguments.clone();
            f.extra.insert("appended_url".into(), url);
            out.push(f);
        }
    }
    out
}

/// Chromium 系浏览器的用户数据目录（相对 %LOCALAPPDATA% 或 %APPDATA%）。
const CHROMIUM: &[(&str, &str, bool)] = &[
    ("chrome", r"Google\Chrome\User Data", false),
    ("edge", r"Microsoft\Edge\User Data", false),
    ("brave", r"BraveSoftware\Brave-Browser\User Data", false),
    ("360se", r"360se6\User Data", true),
    ("360chrome", r"360Chrome\Chrome\User Data", false),
    ("qqbrowser", r"Tencent\QQBrowser\User Data", false),
];

fn browsers(env: &PathEnv) -> Vec<Finding> {
    let mut out = vec![];
    for (name, rel, roaming) in CHROMIUM {
        let base = PathBuf::from(if *roaming {
            &env.app_data
        } else {
            &env.local_app_data
        })
        .join(rel);
        let Ok(rd) = std::fs::read_dir(&base) else {
            continue;
        };
        for e in rd.flatten() {
            let profile = e.file_name().to_string_lossy().to_string();
            if !(profile == "Default" || profile.starts_with("Profile ")) {
                continue;
            }
            let prefs = e.path().join("Preferences");
            if let Ok(json) = std::fs::read_to_string(&prefs) {
                out.extend(browser::chromium_findings(
                    name,
                    &profile,
                    &prefs.to_string_lossy(),
                    &json,
                ));
            }
        }
    }
    let ff = PathBuf::from(&env.app_data).join(r"Mozilla\Firefox\Profiles");
    if let Ok(rd) = std::fs::read_dir(ff) {
        for e in rd.flatten() {
            let prefs = e.path().join("prefs.js");
            if let Ok(c) = std::fs::read_to_string(&prefs) {
                out.extend(browser::firefox_findings(
                    &e.file_name().to_string_lossy(),
                    &prefs.to_string_lossy(),
                    &c,
                ));
            }
        }
    }
    out
}

pub fn hosts_path() -> PathBuf {
    let sr = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    Path::new(&sr).join(r"System32\drivers\etc\hosts")
}

/// 系统关键进程里非系统目录的模块（疑似注入）。
fn injected_modules(env: &PathEnv) -> Vec<Finding> {
    const HOSTS: &[&str] = &[
        "explorer.exe",
        "svchost.exe",
        "winlogon.exe",
        "dwm.exe",
        "sihost.exe",
    ];
    let mut out = vec![];
    for p in process::list().unwrap_or_default() {
        if !HOSTS.contains(&p.name.to_ascii_lowercase().as_str()) {
            continue;
        }
        for m in process::modules(p.pid).unwrap_or_default() {
            let n = env.normalize_path(&m).to_uppercase();
            if n.starts_with("%SYSTEMROOT%")
                || n.starts_with("%PROGRAMFILES%")
                || n.starts_with("%PROGRAMFILES(X86)%")
            {
                continue;
            }
            let mut f = Finding::new(
                ItemKind::Module,
                format!("{}:{}", p.name, m),
                m.rsplit('\\').next().unwrap_or(&m),
            );
            f.target = Some(m.clone());
            f.extra.insert("host_process".into(), p.name.clone());
            f.extra.insert("pid".into(), p.pid.to_string());
            out.push(f);
        }
    }
    out
}

/// 运行中的进程作为发现项（用于规则匹配冒充系统进程等）。
fn process_findings() -> Vec<Finding> {
    process::list()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.pid > 4)
        .filter_map(|p| {
            let path = p.path?;
            let mut f = Finding::new(ItemKind::Process, format!("pid:{}", p.pid), &p.name);
            f.target = Some(path);
            f.extra.insert("pid".into(), p.pid.to_string());
            Some(f)
        })
        .collect()
}

pub fn scan_all(env: &PathEnv, sig: &mut SigCache, progress: Progress) -> Vec<Finding> {
    let lookup = |n: &str| env_lookup(n);
    let mut all: Vec<Finding> = vec![];
    let mut step = |name: &str, v: Vec<Finding>| {
        all.extend(v);
        progress(name, all.len());
    };
    step("进程", process_findings());
    step("注入模块", injected_modules(env));
    step("启动项", registry::run_keys(&lookup));
    step("启动文件夹", startup_folders(env));
    step("Winlogon", registry::winlogon(&lookup));
    step("AppInit", registry::app_init(&lookup));
    step("映像劫持", registry::ifeo(&lookup));
    step("计划任务", tasks::scan(&lookup));
    step("服务", services::scan(&lookup));
    step("浏览器", browsers(env));
    step("浏览器策略", registry::browser_policies());
    step("快捷方式", shortcuts(env));
    let hp = hosts_path();
    step(
        "hosts",
        std::fs::read_to_string(&hp)
            .map(|c| hosts::findings(&c, &hp.to_string_lossy()))
            .unwrap_or_default(),
    );
    step("代理", registry::proxy());
    step("已安装软件", registry::installed_programs(&lookup));

    for f in all.iter_mut() {
        if let Some(t) = f.target.clone() {
            let (s, h) = sig.get(&t);
            f.signature = s;
            f.sha256 = h;
        }
    }
    progress("签名校验", all.len());
    all
}

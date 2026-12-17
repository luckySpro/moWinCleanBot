//! 注册表扫描（启动项、Winlogon、AppInit、IFEO、浏览器策略、代理）与读写辅助。

use crate::cmdline::target_of;
use mowin_core::model::{Finding, ItemKind};
use serde::{Deserialize, Serialize};
use winreg::enums::*;
use winreg::{RegKey, RegValue};

pub fn split_root(path: &str) -> Option<(RegKey, &str)> {
    let (root, rest) = path.split_once('\\')?;
    let hk = match root.to_ascii_uppercase().as_str() {
        "HKLM" | "HKEY_LOCAL_MACHINE" => HKEY_LOCAL_MACHINE,
        "HKCU" | "HKEY_CURRENT_USER" => HKEY_CURRENT_USER,
        "HKU" | "HKEY_USERS" => HKEY_USERS,
        _ => return None,
    };
    Some((RegKey::predef(hk), rest))
}

fn open(path: &str) -> Option<RegKey> {
    let (root, sub) = split_root(path)?;
    root.open_subkey_with_flags(sub, KEY_READ).ok()
}

/// 注册表值备份，用于撤销。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValueBackup {
    pub key: String,
    pub value: String,
    /// None 表示原来不存在。
    pub vtype: Option<u32>,
    pub bytes: Vec<u8>,
}

pub fn backup_value(key: &str, value: &str) -> std::io::Result<ValueBackup> {
    let (root, sub) = split_root(key).ok_or_else(|| std::io::Error::other("无效的注册表根"))?;
    let k = root.open_subkey_with_flags(sub, KEY_READ)?;
    Ok(match k.get_raw_value(value) {
        Ok(v) => ValueBackup {
            key: key.into(),
            value: value.into(),
            vtype: Some(v.vtype as u32),
            bytes: v.bytes.to_vec(),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => ValueBackup {
            key: key.into(),
            value: value.into(),
            vtype: None,
            bytes: vec![],
        },
        Err(e) => return Err(e),
    })
}

fn reg_type(t: u32) -> Option<RegType> {
    Some(match t {
        0 => REG_NONE,
        1 => REG_SZ,
        2 => REG_EXPAND_SZ,
        3 => REG_BINARY,
        4 => REG_DWORD,
        5 => REG_DWORD_BIG_ENDIAN,
        6 => REG_LINK,
        7 => REG_MULTI_SZ,
        8 => REG_RESOURCE_LIST,
        9 => REG_FULL_RESOURCE_DESCRIPTOR,
        10 => REG_RESOURCE_REQUIREMENTS_LIST,
        11 => REG_QWORD,
        _ => return None,
    })
}

pub fn restore_value(b: &ValueBackup) -> std::io::Result<()> {
    let (root, sub) = split_root(&b.key).ok_or_else(|| std::io::Error::other("无效的注册表根"))?;
    let (k, _) = root.create_subkey(sub)?;
    match b.vtype {
        Some(t) => {
            let vtype =
                reg_type(t).ok_or_else(|| std::io::Error::other(format!("未知注册表类型 {t}")))?;
            k.set_raw_value(
                &b.value,
                &RegValue {
                    vtype,
                    bytes: b.bytes.clone(),
                },
            )
        }
        None => match k.delete_value(&b.value) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            r => r,
        },
    }
}

pub fn delete_value(key: &str, value: &str) -> std::io::Result<()> {
    let (root, sub) = split_root(key).ok_or_else(|| std::io::Error::other("无效的注册表根"))?;
    root.open_subkey_with_flags(sub, KEY_SET_VALUE)?
        .delete_value(value)
}

pub fn set_string(key: &str, value: &str, data: &str) -> std::io::Result<()> {
    let (root, sub) = split_root(key).ok_or_else(|| std::io::Error::other("无效的注册表根"))?;
    root.open_subkey_with_flags(sub, KEY_SET_VALUE)?
        .set_value(value, &data.to_string())
}

fn reg_finding(
    kind: ItemKind,
    key: &str,
    value: &str,
    data: &str,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Finding {
    let mut f = Finding::new(kind, format!(r"{key}\{value}"), value);
    f.command_line = Some(data.into());
    f.target = target_of(data, lookup);
    f.extra.insert("reg_key".into(), key.into());
    f.extra.insert("reg_value".into(), value.into());
    f
}

const RUN_KEYS: &[&str] = &[
    r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run",
    r"HKLM\Software\Microsoft\Windows\CurrentVersion\RunOnce",
    r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
    r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce",
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\RunOnce",
    r"HKLM\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run",
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run",
];

pub fn run_keys(lookup: &dyn Fn(&str) -> Option<String>) -> Vec<Finding> {
    let mut out = vec![];
    for key in RUN_KEYS {
        let Some(k) = open(key) else { continue };
        for (name, v) in k.enum_values().flatten() {
            let data = v.to_string();
            if !data.is_empty() {
                out.push(reg_finding(ItemKind::RunKey, key, &name, &data, lookup));
            }
        }
    }
    out
}

const WINLOGON: &[(&str, &str, &str)] = &[
    (
        r"HKLM\Software\Microsoft\Windows NT\CurrentVersion\Winlogon",
        "Shell",
        "explorer.exe",
    ),
    (
        r"HKLM\Software\Microsoft\Windows NT\CurrentVersion\Winlogon",
        "Userinit",
        r"C:\Windows\system32\userinit.exe,",
    ),
    (
        r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon",
        "Shell",
        "explorer.exe",
    ),
];

pub fn winlogon(lookup: &dyn Fn(&str) -> Option<String>) -> Vec<Finding> {
    let mut out = vec![];
    for (key, value, default) in WINLOGON {
        let Some(k) = open(key) else { continue };
        let Ok(data) = k.get_value::<String, _>(value) else {
            continue;
        };
        let normal = data
            .trim()
            .trim_end_matches(',')
            .eq_ignore_ascii_case(default.trim_end_matches(','));
        if !normal {
            let mut f = reg_finding(ItemKind::Winlogon, key, value, &data, lookup);
            f.extra.insert("default".into(), default.to_string());
            out.push(f);
        }
    }
    out
}

pub fn app_init(lookup: &dyn Fn(&str) -> Option<String>) -> Vec<Finding> {
    let mut out = vec![];
    for key in [
        r"HKLM\Software\Microsoft\Windows NT\CurrentVersion\Windows",
        r"HKLM\Software\WOW6432Node\Microsoft\Windows NT\CurrentVersion\Windows",
    ] {
        let Some(k) = open(key) else { continue };
        let Ok(data) = k.get_value::<String, _>("AppInit_DLLs") else {
            continue;
        };
        for dll in data.split([',', ' ']).filter(|s| !s.is_empty()) {
            let mut f = reg_finding(ItemKind::AppInitDll, key, "AppInit_DLLs", &data, lookup);
            f.target = target_of(dll, lookup);
            f.name = dll.rsplit('\\').next().unwrap_or(dll).into();
            out.push(f);
        }
    }
    out
}

pub fn ifeo(lookup: &dyn Fn(&str) -> Option<String>) -> Vec<Finding> {
    let mut out = vec![];
    for base in [
        r"HKLM\Software\Microsoft\Windows NT\CurrentVersion\Image File Execution Options",
        r"HKLM\Software\WOW6432Node\Microsoft\Windows NT\CurrentVersion\Image File Execution Options",
    ] {
        let Some(k) = open(base) else { continue };
        for sub in k.enum_keys().flatten() {
            let Ok(sk) = k.open_subkey(&sub) else {
                continue;
            };
            if let Ok(dbg) = sk.get_value::<String, _>("Debugger") {
                let key = format!(r"{base}\{sub}");
                let mut f = reg_finding(ItemKind::Ifeo, &key, "Debugger", &dbg, lookup);
                f.name = sub.clone();
                out.push(f);
            }
        }
    }
    out
}

const POLICY_KEYS: &[(&str, &str)] = &[
    (r"HKLM\Software\Policies\Google\Chrome", "chrome"),
    (r"HKCU\Software\Policies\Google\Chrome", "chrome"),
    (r"HKLM\Software\Policies\Microsoft\Edge", "edge"),
    (r"HKCU\Software\Policies\Microsoft\Edge", "edge"),
];
const POLICY_VALUES: &[&str] = &[
    "HomepageLocation",
    "HomepageIsNewTabPage",
    "RestoreOnStartup",
    "NewTabPageLocation",
    "DefaultSearchProviderSearchURL",
    "DefaultSearchProviderEnabled",
];
const POLICY_LISTS: &[&str] = &["RestoreOnStartupURLs", "ExtensionInstallForcelist"];

pub fn browser_policies() -> Vec<Finding> {
    let mut out = vec![];
    for (key, browser) in POLICY_KEYS {
        let Some(k) = open(key) else { continue };
        for (name, v) in k.enum_values().flatten() {
            if POLICY_VALUES.iter().any(|p| p.eq_ignore_ascii_case(&name)) {
                let mut f = Finding::new(
                    ItemKind::BrowserPolicy,
                    format!(r"{key}\{name}"),
                    format!("{browser} 策略 {name}"),
                );
                f.command_line = Some(v.to_string());
                f.extra.insert("browser".into(), browser.to_string());
                f.extra.insert("reg_key".into(), key.to_string());
                f.extra.insert("reg_value".into(), name.clone());
                out.push(f);
            }
        }
        for list in POLICY_LISTS {
            let sub = format!(r"{key}\{list}");
            let Some(lk) = open(&sub) else { continue };
            for (name, v) in lk.enum_values().flatten() {
                let mut f = Finding::new(
                    ItemKind::BrowserPolicy,
                    format!(r"{sub}\{name}"),
                    format!("{browser} {list}"),
                );
                f.command_line = Some(v.to_string());
                f.extra.insert("browser".into(), browser.to_string());
                f.extra.insert("reg_key".into(), sub.clone());
                f.extra.insert("reg_value".into(), name.clone());
                out.push(f);
            }
        }
    }
    out
}

pub const INTERNET_SETTINGS: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings";

pub fn proxy() -> Vec<Finding> {
    let Some(k) = open(INTERNET_SETTINGS) else {
        return vec![];
    };
    let enabled = k.get_value::<u32, _>("ProxyEnable").unwrap_or(0) == 1;
    let server = k.get_value::<String, _>("ProxyServer").unwrap_or_default();
    let pac = k
        .get_value::<String, _>("AutoConfigURL")
        .unwrap_or_default();
    if !(enabled && !server.is_empty()) && pac.is_empty() {
        return vec![];
    }
    let mut f = Finding::new(ItemKind::Proxy, INTERNET_SETTINGS, "系统代理");
    f.command_line = Some(if pac.is_empty() {
        server.clone()
    } else {
        pac.clone()
    });
    f.extra.insert("proxy_server".into(), server);
    f.extra.insert("pac_url".into(), pac);
    vec![f]
}

/// 关闭代理：ProxyEnable=0，删除 AutoConfigURL。调用前应先备份三个值。
pub fn reset_proxy() -> std::io::Result<()> {
    let (root, sub) = split_root(INTERNET_SETTINGS).expect("固定路径");
    let k = root.open_subkey_with_flags(sub, KEY_SET_VALUE)?;
    k.set_value("ProxyEnable", &0u32)?;
    match k.delete_value("AutoConfigURL") {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

pub fn set_dword(key: &str, value: &str, data: u32) -> std::io::Result<()> {
    let (root, sub) = split_root(key).ok_or_else(|| std::io::Error::other("无效的注册表根"))?;
    root.open_subkey_with_flags(sub, KEY_SET_VALUE)?
        .set_value(value, &data)
}

const UNINSTALL_KEYS: &[&str] = &[
    r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall",
    r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall",
];

/// 已安装软件（只列有显示名、非系统组件、可卸载的条目）。
pub fn installed_programs(lookup: &dyn Fn(&str) -> Option<String>) -> Vec<Finding> {
    let mut out = vec![];
    for root in UNINSTALL_KEYS {
        let Some(k) = open(root) else { continue };
        for sub in k.enum_keys().flatten() {
            let Ok(e) = k.open_subkey_with_flags(&sub, KEY_READ) else {
                continue;
            };
            let get = |n: &str| {
                e.get_value::<String, _>(n)
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            };
            let Some(name) = get("DisplayName") else {
                continue;
            };
            if e.get_value::<u32, _>("SystemComponent").unwrap_or(0) == 1
                || get("UninstallString").is_none()
            {
                continue;
            }
            let mut f = Finding::new(
                ItemKind::InstalledProgram,
                format!(r"{root}\{sub}"),
                name.clone(),
            );
            f.product = Some(name);
            if let Some(icon) = get("DisplayIcon") {
                f.target = target_of(icon.split(',').next().unwrap_or(&icon), lookup);
            }
            for (field, key) in [
                ("Publisher", "publisher"),
                ("DisplayVersion", "version"),
                ("InstallLocation", "install_location"),
            ] {
                if let Some(v) = get(field) {
                    f.extra.insert(key.into(), v);
                }
            }
            out.push(f);
        }
    }
    out
}

/// 读取卸载命令：只从 Uninstall 键读取，优先 UninstallString（带界面，让用户看到并确认卸载）。
pub fn uninstall_command(key: &str) -> std::io::Result<String> {
    let k = open(key)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "卸载信息不存在"))?;
    k.get_value::<String, _>("UninstallString")
}

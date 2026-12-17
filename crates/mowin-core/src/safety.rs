//! 安全策略：任何来源（内置规则、云端规则、AI）给出的动作，执行前都必须通过这里。
//!
//! 硬编码的保护项只能由规则包**追加**，不能删除。

use crate::action::Action;
use crate::normalize::PathEnv;
use serde::{Deserialize, Serialize};

/// 绝不挂起或结束的系统进程（位于系统目录时）。
pub const PROTECTED_PROCESSES: &[&str] = &[
    "system",
    "registry",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
    "svchost.exe",
    "fontdrvhost.exe",
    "dwm.exe",
    "explorer.exe",
    "sihost.exe",
    "ctfmon.exe",
    "taskhostw.exe",
    "runtimebroker.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "audiodg.exe",
    "spoolsv.exe",
    "wudfhost.exe",
    "conhost.exe",
    "dllhost.exe",
    "msmpeng.exe",
    "nissrv.exe",
    "securityhealthservice.exe",
    "smartscreen.exe",
    "memory compression",
];

/// 安全软件进程（不论路径都不触碰，避免与杀软冲突）。
pub const SECURITY_PRODUCT_PROCESSES: &[&str] = &[
    "msmpeng.exe",
    "mpdefendercoreservice.exe",
    "hipsdaemon.exe",
    "hipstray.exe",
    "usysdiag.exe",
    "360tray.exe",
    "zhudongfangyu.exe",
    "360sd.exe",
    "qqpcrtp.exe",
    "qqpctray.exe",
    "avp.exe",
    "avgsvc.exe",
    "avastsvc.exe",
    "mbamservice.exe",
    "ekrn.exe",
    "bdagent.exe",
    "kxetray.exe",
];

/// 绝不禁用或删除的服务。
pub const PROTECTED_SERVICES: &[&str] = &[
    "windefend",
    "wdnissvc",
    "sense",
    "securityhealthservice",
    "mpssvc",
    "bfe",
    "wscsvc",
    "eventlog",
    "rpcss",
    "rpceptmapper",
    "dcomlaunch",
    "dhcp",
    "dnscache",
    "nsi",
    "lanmanworkstation",
    "cryptsvc",
    "trustedinstaller",
    "wuauserv",
    "usosvc",
    "winmgmt",
    "schedule",
    "plugplay",
    "power",
    "profsvc",
    "samss",
    "lsm",
    "gpsvc",
    "themes",
    "audiosrv",
    "audioendpointbuilder",
    "wlansvc",
    "netprofm",
    "winhttpautoproxysvc",
    "bits",
    "vss",
    "srservice",
    "mocleanbot-helper",
];

/// 允许删除其中注册表值的键（前缀，不区分大小写）。其他键一律拒绝。
pub const DELETABLE_REG_KEY_PREFIXES: &[&str] = &[
    r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run",
    r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
    r"HKLM\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run",
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run",
    r"HKLM\Software\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\",
    r"HKLM\Software\WOW6432Node\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\",
    r"HKLM\Software\Microsoft\Windows NT\CurrentVersion\Windows",
    r"HKLM\Software\WOW6432Node\Microsoft\Windows NT\CurrentVersion\Windows",
    r"HKLM\Software\Policies\Google\Chrome",
    r"HKCU\Software\Policies\Google\Chrome",
    r"HKLM\Software\Policies\Microsoft\Edge",
    r"HKCU\Software\Policies\Microsoft\Edge",
    r"HKLM\Software\Policies\Mozilla\Firefox",
];

/// 允许被恢复为默认值的注册表值：(键, 值名, 默认值)。
pub const RESTORABLE_REG_VALUES: &[(&str, &str, &str)] = &[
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

/// 规则包可以追加的保护项。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProtectedAdditions {
    pub processes: Vec<String>,
    pub services: Vec<String>,
    pub path_prefixes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "code", content = "detail", rename_all = "snake_case")]
pub enum SafetyViolation {
    #[error("{0} 是受保护的系统或安全软件进程")]
    ProtectedProcess(String),
    #[error("{0} 是受保护的系统服务")]
    ProtectedService(String),
    #[error("{0} 位于受保护目录")]
    ProtectedPath(String),
    #[error("不允许修改注册表键 {0}")]
    RegistryKeyNotAllowed(String),
    #[error("微软目录下的计划任务 {0} 只能禁用，不能删除")]
    MicrosoftTaskDelete(String),
    #[error("不能对本程序自身执行此操作")]
    SelfTarget,
}

#[derive(Debug, Clone)]
pub struct SafetyPolicy {
    pub env: PathEnv,
    pub additions: ProtectedAdditions,
    /// 本程序的进程映像名（小写）。
    pub self_images: Vec<String>,
}

impl SafetyPolicy {
    pub fn new(env: PathEnv) -> Self {
        SafetyPolicy {
            env,
            additions: ProtectedAdditions::default(),
            self_images: vec!["mocleanbot.exe".into(), "mowin-helper.exe".into()],
        }
    }

    pub fn with_additions(mut self, additions: ProtectedAdditions) -> Self {
        self.additions = additions;
        self
    }

    /// 进程是否受保护：系统目录下的系统进程、任何位置的安全软件、本程序自身、规则包追加项。
    pub fn is_protected_process(&self, image_path: &str) -> bool {
        let name = file_name(image_path).to_lowercase();
        if SECURITY_PRODUCT_PROCESSES.contains(&name.as_str()) || self.self_images.contains(&name) {
            return true;
        }
        if self
            .additions
            .processes
            .iter()
            .any(|p| p.eq_ignore_ascii_case(&name))
        {
            return true;
        }
        let in_system = self.env.is_system_path(image_path) || !image_path.contains('\\');
        in_system && PROTECTED_PROCESSES.contains(&name.as_str())
    }

    pub fn is_protected_service(&self, name: &str) -> bool {
        let n = name.to_lowercase();
        PROTECTED_SERVICES.contains(&n.as_str())
            || self
                .additions
                .services
                .iter()
                .any(|s| s.eq_ignore_ascii_case(&n))
    }

    fn is_protected_path(&self, path: &str) -> bool {
        let n = self.env.normalize_path(path).to_uppercase();
        let builtin = [
            "%SYSTEMROOT%",
            r"%PROGRAMFILES%\WINDOWS DEFENDER",
            r"%PROGRAMDATA%\MICROSOFT\WINDOWS DEFENDER",
        ];
        builtin.iter().any(|p| n.starts_with(p))
            || self
                .additions
                .path_prefixes
                .iter()
                .any(|p| n.starts_with(&p.to_uppercase()))
            || self
                .self_images
                .iter()
                .any(|s| n.ends_with(&format!(r"\{}", s.to_uppercase())))
    }

    /// 校验单个动作。
    pub fn check(&self, action: &Action) -> Result<(), SafetyViolation> {
        match action {
            Action::SuspendProcess { image, .. } | Action::KillProcess { image, .. } => {
                if self.self_images.contains(&file_name(image).to_lowercase()) {
                    return Err(SafetyViolation::SelfTarget);
                }
                if self.is_protected_process(image) {
                    return Err(SafetyViolation::ProtectedProcess(file_name(image).into()));
                }
            }
            Action::ResumeProcess { .. } => {}
            Action::DeleteRegValue { key, .. } | Action::RemoveBrowserPolicy { key, .. } => {
                let k = key.to_lowercase();
                if !DELETABLE_REG_KEY_PREFIXES
                    .iter()
                    .any(|p| k.starts_with(&p.to_lowercase()))
                {
                    return Err(SafetyViolation::RegistryKeyNotAllowed(key.clone()));
                }
                // 只允许 Windows 键下的 AppInit_DLLs
                if k.ends_with(r"\currentversion\windows")
                    && !matches!(action, Action::DeleteRegValue { value, .. } if value.eq_ignore_ascii_case("AppInit_DLLs"))
                {
                    return Err(SafetyViolation::RegistryKeyNotAllowed(key.clone()));
                }
            }
            Action::RestoreRegValue {
                key,
                value,
                default,
            } => {
                let ok = RESTORABLE_REG_VALUES.iter().any(|(k, v, d)| {
                    k.eq_ignore_ascii_case(key)
                        && v.eq_ignore_ascii_case(value)
                        && d.eq_ignore_ascii_case(default)
                });
                if !ok {
                    return Err(SafetyViolation::RegistryKeyNotAllowed(format!(
                        "{key}\\{value}"
                    )));
                }
            }
            Action::DeleteTask { path } => {
                if path.to_lowercase().starts_with(r"\microsoft\") {
                    return Err(SafetyViolation::MicrosoftTaskDelete(path.clone()));
                }
            }
            Action::DisableTask { .. } => {}
            Action::DisableService { name }
            | Action::DeleteService { name }
            | Action::SetServiceManual { name } => {
                if self.is_protected_service(name) {
                    return Err(SafetyViolation::ProtectedService(name.clone()));
                }
            }
            Action::QuarantineFile { path, .. } | Action::FixShortcutArgs { path } => {
                if matches!(action, Action::QuarantineFile { .. }) && self.is_protected_path(path) {
                    return Err(SafetyViolation::ProtectedPath(
                        self.env.normalize_path(path),
                    ));
                }
            }
            Action::RunUninstaller { key, .. } => {
                let k = key.to_lowercase();
                let ok = [
                    r"hklm\software\microsoft\windows\currentversion\uninstall\",
                    r"hklm\software\wow6432node\microsoft\windows\currentversion\uninstall\",
                    r"hkcu\software\microsoft\windows\currentversion\uninstall\",
                ]
                .iter()
                .any(|p| k.starts_with(p) && k.len() > p.len() && !k[p.len()..].contains('\\'));
                if !ok {
                    return Err(SafetyViolation::RegistryKeyNotAllowed(key.clone()));
                }
            }
            Action::ResetBrowserSetting { .. }
            | Action::RemoveBrowserExtension { .. }
            | Action::ResetProxy
            | Action::RestoreHostsEntry { .. }
            | Action::RemoveWmiSubscription { .. }
            | Action::RemoveRootCert { .. } => {}
        }
        Ok(())
    }

    /// 校验整份计划，返回 (通过的动作, 被拒绝的动作及原因)。
    pub fn filter(&self, plan: Vec<Action>) -> (Vec<Action>, Vec<(Action, SafetyViolation)>) {
        let mut ok = Vec::new();
        let mut rejected = Vec::new();
        for a in plan {
            match self.check(&a) {
                Ok(()) => ok.push(a),
                Err(e) => rejected.push((a, e)),
            }
        }
        (ok, rejected)
    }
}

fn file_name(path: &str) -> &str {
    path.trim_matches('"')
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> SafetyPolicy {
        SafetyPolicy::new(PathEnv::example("u"))
    }

    #[test]
    fn real_svchost_is_protected_but_fake_one_is_not() {
        let p = policy();
        let real = Action::KillProcess {
            pid: 4,
            image: r"C:\Windows\System32\svchost.exe".into(),
        };
        let fake = Action::KillProcess {
            pid: 9,
            image: r"C:\Users\u\AppData\Roaming\svchost.exe".into(),
        };
        assert!(matches!(
            p.check(&real),
            Err(SafetyViolation::ProtectedProcess(_))
        ));
        assert!(p.check(&fake).is_ok());
    }

    #[test]
    fn security_software_protected_anywhere() {
        let p = policy();
        let a = Action::SuspendProcess {
            pid: 1,
            image: r"D:\Huorong\HipsDaemon.exe".into(),
        };
        assert!(p.check(&a).is_err());
    }

    #[test]
    fn self_cannot_be_targeted() {
        let p = policy();
        let a = Action::KillProcess {
            pid: 1,
            image: r"C:\Program Files\moCleanBot\mocleanbot.exe".into(),
        };
        assert_eq!(p.check(&a), Err(SafetyViolation::SelfTarget));
    }

    #[test]
    fn registry_allowlist() {
        let p = policy();
        let run = Action::DeleteRegValue {
            key: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".into(),
            value: "PopNews".into(),
        };
        let svc = Action::DeleteRegValue {
            key: r"HKLM\System\CurrentControlSet\Services\X".into(),
            value: "ImagePath".into(),
        };
        let winkey_other = Action::DeleteRegValue {
            key: r"HKLM\Software\Microsoft\Windows NT\CurrentVersion\Windows".into(),
            value: "Load".into(),
        };
        let appinit = Action::DeleteRegValue {
            key: r"HKLM\Software\Microsoft\Windows NT\CurrentVersion\Windows".into(),
            value: "AppInit_DLLs".into(),
        };
        assert!(p.check(&run).is_ok());
        assert!(p.check(&svc).is_err());
        assert!(p.check(&winkey_other).is_err());
        assert!(p.check(&appinit).is_ok());
    }

    #[test]
    fn winlogon_restore_only_to_known_default() {
        let p = policy();
        let good = Action::RestoreRegValue {
            key: r"HKLM\Software\Microsoft\Windows NT\CurrentVersion\Winlogon".into(),
            value: "Shell".into(),
            default: "explorer.exe".into(),
        };
        let bad = Action::RestoreRegValue {
            key: r"HKLM\Software\Microsoft\Windows NT\CurrentVersion\Winlogon".into(),
            value: "Shell".into(),
            default: "evil.exe".into(),
        };
        assert!(p.check(&good).is_ok());
        assert!(p.check(&bad).is_err());
    }

    #[test]
    fn services_and_paths() {
        let p = policy();
        assert!(p
            .check(&Action::DisableService {
                name: "WinDefend".into()
            })
            .is_err());
        assert!(p
            .check(&Action::DisableService {
                name: "DriverBoostSvc".into()
            })
            .is_ok());
        assert!(p
            .check(&Action::QuarantineFile {
                path: r"C:\Windows\System32\kernel32.dll".into(),
                expect_sha256: None
            })
            .is_err());
        assert!(p
            .check(&Action::QuarantineFile {
                path: r"C:\Users\u\AppData\Roaming\kx8\run.exe".into(),
                expect_sha256: None
            })
            .is_ok());
        assert!(p
            .check(&Action::DeleteTask {
                path: r"\Microsoft\Windows\UpdateSvcX".into()
            })
            .is_err());
        assert!(p
            .check(&Action::DisableTask {
                path: r"\Microsoft\Windows\UpdateSvcX".into()
            })
            .is_ok());
    }

    #[test]
    fn additions_extend_protection() {
        let p = policy().with_additions(ProtectedAdditions {
            processes: vec!["mytool.exe".into()],
            ..Default::default()
        });
        assert!(p
            .check(&Action::KillProcess {
                pid: 1,
                image: r"C:\x\mytool.exe".into()
            })
            .is_err());
    }
}

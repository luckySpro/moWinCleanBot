//! 规则：匹配条件 + 修复步骤。
//!
//! 修复步骤 [`Step`] 只能作用于被匹配到的那个发现项本身，规则无法指向任意文件或注册表，
//! 这样即使规则包被投毒，影响范围也限定在规则命中的条目上（再加上 [`crate::safety`] 的二次校验）。

use crate::action::{Action, BrowserSetting};
use crate::glob;
use crate::model::{Finding, ItemKind, Signature, Verdict};
use crate::normalize::PathEnv;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub id: String,
    pub name: String,
    /// 给用户看的原因说明。
    pub reason_zh: String,
    pub verdict: Verdict,
    #[serde(default = "one")]
    pub confidence: f32,
    #[serde(rename = "match")]
    pub matcher: Match,
    #[serde(default)]
    pub steps: Vec<Step>,
    /// 覆盖默认勾选（默认只有恶意项勾选）。用于「推荐」级的优化项。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    /// 标签：`conflict`（会拦截/还原修复的软件，界面顶部专门提示）、`recommended` / `optional`（优化档位）等。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

fn one() -> f32 {
    1.0
}

/// 匹配条件：所有给出的条件同时满足才算命中；列表类条件命中其一即可。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Match {
    pub kinds: Vec<ItemKind>,
    pub sha256: Vec<String>,
    /// 签名者：精确名称，或 `@unsigned`（无签名）、`@invalid`（签名无效）、`@untrusted`（两者之一）。
    pub signer: Vec<String>,
    /// 目标文件路径通配（作用于规范化后的路径，如 `%APPDATA%\*\run.exe`）。
    pub target: Vec<String>,
    /// 位置通配（注册表键值、任务路径等）。
    pub location: Vec<String>,
    /// 名称正则（不区分大小写）。
    pub name_regex: Option<String>,
    /// 命令行包含其一（不区分大小写）。
    pub command_line_contains: Vec<String>,
    /// 额外字段的正则，例如 `trigger = "every_\\d+m"`。
    pub extra: BTreeMap<String, String>,
}

/// 修复步骤，解析时结合发现项生成具体 [`Action`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Step {
    /// 删除条目本身（注册表值、任务、服务、扩展、策略、hosts 行……）。
    RemoveEntry,
    /// 禁用条目（任务、服务），不删除。
    Disable,
    /// 把指向的文件移入隔离区。
    QuarantineTarget,
    SuspendProcess,
    KillProcess,
    ResetBrowser {
        setting: BrowserSetting,
    },
    FixShortcut,
    RestoreDefault,
    /// 服务改为手动启动。
    SetManual,
    /// 运行已安装软件的官方卸载程序。
    Uninstall,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum RuleError {
    #[error("规则 {rule} 的正则/通配无效：{msg}")]
    BadPattern { rule: String, msg: String },
    #[error("步骤 {step:?} 不适用于 {kind:?}，或发现项缺少字段 {field}")]
    NotApplicable {
        step: Step,
        kind: ItemKind,
        field: &'static str,
    },
}

/// 预编译后的规则。
#[derive(Debug, Clone)]
pub struct CompiledRule {
    pub rule: Rule,
    target: Vec<Regex>,
    location: Vec<Regex>,
    name: Option<Regex>,
    extra: Vec<(String, Regex)>,
}

impl CompiledRule {
    pub fn compile(rule: Rule) -> Result<Self, RuleError> {
        let bad = |e: regex::Error| RuleError::BadPattern {
            rule: rule.id.clone(),
            msg: e.to_string(),
        };
        let target = rule
            .matcher
            .target
            .iter()
            .map(|p| glob::compile(p))
            .collect::<Result<_, _>>()
            .map_err(bad)?;
        let location = rule
            .matcher
            .location
            .iter()
            .map(|p| glob::compile(p))
            .collect::<Result<_, _>>()
            .map_err(bad)?;
        let name = rule
            .matcher
            .name_regex
            .as_deref()
            .map(|r| Regex::new(&format!("(?i){r}")))
            .transpose()
            .map_err(bad)?;
        let extra = rule
            .matcher
            .extra
            .iter()
            .map(|(k, v)| Regex::new(&format!("(?i){v}")).map(|r| (k.clone(), r)))
            .collect::<Result<_, _>>()
            .map_err(bad)?;
        Ok(CompiledRule {
            rule,
            target,
            location,
            name,
            extra,
        })
    }

    pub fn matches(&self, f: &Finding, env: &PathEnv) -> bool {
        let m = &self.rule.matcher;
        if !m.kinds.is_empty() && !m.kinds.contains(&f.kind) {
            return false;
        }
        if !m.sha256.is_empty() {
            match &f.sha256 {
                Some(h) if m.sha256.iter().any(|x| x.eq_ignore_ascii_case(h)) => {}
                _ => return false,
            }
        }
        if !m.signer.is_empty() && !m.signer.iter().any(|s| signer_matches(s, &f.signature)) {
            return false;
        }
        if !self.target.is_empty() {
            let Some(t) = &f.target else { return false };
            let n = env.normalize_path(t);
            if !self.target.iter().any(|r| r.is_match(&n) || r.is_match(t)) {
                return false;
            }
        }
        if !self.location.is_empty() && !self.location.iter().any(|r| r.is_match(&f.location)) {
            return false;
        }
        if let Some(r) = &self.name {
            if !r.is_match(&f.name) {
                return false;
            }
        }
        if !m.command_line_contains.is_empty() {
            let cmd = f.command_line.as_deref().unwrap_or("").to_lowercase();
            if !m
                .command_line_contains
                .iter()
                .any(|s| cmd.contains(&s.to_lowercase()))
            {
                return false;
            }
        }
        self.extra
            .iter()
            .all(|(k, r)| f.extra.get(k).is_some_and(|v| r.is_match(v)))
    }
}

fn signer_matches(pattern: &str, sig: &Signature) -> bool {
    match (pattern, sig) {
        ("@unsigned", Signature::Unsigned) => true,
        ("@invalid", Signature::Invalid { .. }) => true,
        ("@untrusted", Signature::Unsigned | Signature::Invalid { .. }) => true,
        (p, Signature::Valid { signer }) if !p.starts_with('@') => p.eq_ignore_ascii_case(signer),
        _ => false,
    }
}

fn field<'a>(f: &'a Finding, step: Step, key: &'static str) -> Result<&'a str, RuleError> {
    f.extra
        .get(key)
        .map(String::as_str)
        .ok_or(RuleError::NotApplicable {
            step,
            kind: f.kind,
            field: key,
        })
}

/// 把步骤落到具体动作。
pub fn resolve(step: Step, f: &Finding) -> Result<Action, RuleError> {
    let na = |field: &'static str| RuleError::NotApplicable {
        step,
        kind: f.kind,
        field,
    };
    use ItemKind as K;
    Ok(match (step, f.kind) {
        (Step::RemoveEntry, K::RunKey | K::AppInitDll | K::Ifeo) => Action::DeleteRegValue {
            key: field(f, step, "reg_key")?.into(),
            value: field(f, step, "reg_value")?.into(),
        },
        (Step::RemoveEntry, K::StartupFolder) => Action::QuarantineFile {
            path: f.location.clone(),
            expect_sha256: None,
        },
        (Step::RemoveEntry, K::ScheduledTask) => Action::DeleteTask {
            path: f.location.clone(),
        },
        (Step::RemoveEntry, K::Service) => Action::DeleteService {
            name: field(f, step, "service_name")?.into(),
        },
        (Step::RemoveEntry, K::BrowserExtension) => Action::RemoveBrowserExtension {
            browser: field(f, step, "browser")?.into(),
            profile: field(f, step, "profile")?.into(),
            extension_id: field(f, step, "extension_id")?.into(),
        },
        (Step::RemoveEntry, K::BrowserPolicy) => Action::RemoveBrowserPolicy {
            key: field(f, step, "reg_key")?.into(),
            value: field(f, step, "reg_value")?.into(),
        },
        (Step::RemoveEntry, K::Hosts) => Action::RestoreHostsEntry {
            line: field(f, step, "line")?.into(),
        },
        (Step::RemoveEntry, K::WmiSubscription) => Action::RemoveWmiSubscription {
            consumer: f.location.clone(),
        },
        (Step::RemoveEntry, K::RootCert) => Action::RemoveRootCert {
            thumbprint: field(f, step, "thumbprint")?.into(),
        },
        (Step::RemoveEntry | Step::RestoreDefault, K::Proxy) => Action::ResetProxy,
        (Step::RemoveEntry | Step::FixShortcut, K::Shortcut) => Action::FixShortcutArgs {
            path: f.location.clone(),
        },
        (Step::RestoreDefault | Step::RemoveEntry, K::Winlogon) => Action::RestoreRegValue {
            key: field(f, step, "reg_key")?.into(),
            value: field(f, step, "reg_value")?.into(),
            default: field(f, step, "default")?.into(),
        },
        (Step::Disable, K::ScheduledTask) => Action::DisableTask {
            path: f.location.clone(),
        },
        (Step::SetManual, K::Service) => Action::SetServiceManual {
            name: field(f, step, "service_name")?.into(),
        },
        (Step::Uninstall, K::InstalledProgram) => Action::RunUninstaller {
            key: f.location.clone(),
            display_name: f.name.clone(),
        },
        (Step::Disable, K::Service) => Action::DisableService {
            name: field(f, step, "service_name")?.into(),
        },
        (Step::QuarantineTarget, _) => Action::QuarantineFile {
            path: f.target.clone().ok_or(na("target"))?,
            expect_sha256: f.sha256.clone(),
        },
        (Step::SuspendProcess | Step::KillProcess, K::Process) => {
            let pid: u32 = field(f, step, "pid")?.parse().map_err(|_| na("pid"))?;
            let image = f.target.clone().ok_or(na("target"))?;
            if step == Step::KillProcess {
                Action::KillProcess { pid, image }
            } else {
                Action::SuspendProcess { pid, image }
            }
        }
        (Step::ResetBrowser { setting }, K::BrowserSetting) => Action::ResetBrowserSetting {
            browser: field(f, step, "browser")?.into(),
            profile: field(f, step, "profile")?.into(),
            setting,
        },
        _ => return Err(na("kind")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> Finding {
        let mut f = Finding::new(
            ItemKind::ScheduledTask,
            r"\Microsoft\Windows\UpdateSvcX",
            "UpdateSvcX",
        );
        f.target = Some(r"C:\Users\u\AppData\Roaming\kx8\run.exe".into());
        f.signature = Signature::Unsigned;
        f.extra.insert("trigger".into(), "every_30m".into());
        f
    }

    fn rule() -> Rule {
        Rule {
            id: "R-ST-0001".into(),
            name: "伪装微软的推广任务".into(),
            reason_zh: "伪装成微软任务，定时拉起无签名程序".into(),
            verdict: Verdict::Malicious,
            confidence: 0.95,
            matcher: Match {
                kinds: vec![ItemKind::ScheduledTask],
                signer: vec!["@untrusted".into()],
                target: vec![r"%APPDATA%\*\*.exe".into()],
                location: vec![r"\Microsoft\**".into()],
                extra: [("trigger".to_string(), r"^every_\d+m$".to_string())].into(),
                ..Default::default()
            },
            steps: vec![Step::Disable, Step::QuarantineTarget],
            checked: None,
            tags: vec![],
        }
    }

    #[test]
    fn rule_matches_all_conditions() {
        let env = PathEnv::example("u");
        let r = CompiledRule::compile(rule()).unwrap();
        assert!(r.matches(&task(), &env));

        let mut signed = task();
        signed.signature = Signature::Valid {
            signer: "Microsoft Windows".into(),
        };
        assert!(!r.matches(&signed, &env));

        let mut other_trigger = task();
        other_trigger.extra.insert("trigger".into(), "logon".into());
        assert!(!r.matches(&other_trigger, &env));
    }

    #[test]
    fn steps_resolve_to_actions_on_the_finding_itself() {
        let f = task();
        assert_eq!(
            resolve(Step::Disable, &f).unwrap(),
            Action::DisableTask {
                path: f.location.clone()
            }
        );
        assert!(matches!(
            resolve(Step::QuarantineTarget, &f).unwrap(),
            Action::QuarantineFile { .. }
        ));
        assert!(resolve(Step::KillProcess, &f).is_err());
    }

    #[test]
    fn bad_regex_is_reported() {
        let mut r = rule();
        r.matcher.name_regex = Some("(".into());
        assert!(matches!(
            CompiledRule::compile(r),
            Err(RuleError::BadPattern { .. })
        ));
    }
}

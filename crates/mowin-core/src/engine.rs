//! 判定引擎：白名单 → 规则 → 启发式，产出带修复计划的 [`Assessment`]。

use crate::action::{Action, Plan};
use crate::model::{Finding, ItemKind, Signature, Verdict};
use crate::normalize::PathEnv;
use crate::rulepack::{PackError, RulePack};
use crate::rules::{resolve, CompiledRule};
use crate::safety::{SafetyPolicy, SafetyViolation};
use serde::{Deserialize, Serialize};

/// 判定来源。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "id", rename_all = "snake_case")]
pub enum Source {
    Protected,
    Whitelist,
    Rule(String),
    Heuristic,
    Cloud(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Assessment {
    pub finding_id: String,
    pub verdict: Verdict,
    pub confidence: f32,
    pub source: Source,
    pub reason_zh: String,
    /// 通过安全校验的修复动作。
    pub plan: Plan,
    /// 被安全策略拦下的动作。
    pub rejected: Vec<(Action, SafetyViolation)>,
    /// 修复方案中是否默认勾选。
    pub checked: bool,
    /// 来自规则的标签（`conflict`、`recommended`、`optional`……）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

impl Assessment {
    pub fn needs_cloud(&self) -> bool {
        self.verdict == Verdict::Unknown
    }
}

pub struct Engine {
    pack_version: String,
    rules: Vec<CompiledRule>,
    pack: RulePack,
    pub policy: SafetyPolicy,
}

impl Engine {
    pub fn new(pack: RulePack, env: PathEnv) -> Result<Self, PackError> {
        let rules = pack.compile()?;
        let policy = SafetyPolicy::new(env).with_additions(pack.protected.clone());
        Ok(Engine {
            pack_version: pack.version.clone(),
            rules,
            pack,
            policy,
        })
    }

    pub fn whitelist(&self) -> &crate::rulepack::Whitelist {
        &self.pack.whitelist
    }

    pub fn pack_version(&self) -> &str {
        &self.pack_version
    }

    fn finish(
        &self,
        f: &Finding,
        verdict: Verdict,
        confidence: f32,
        source: Source,
        reason: String,
        plan: Plan,
    ) -> Assessment {
        let (plan, rejected) = self.policy.filter(plan);
        Assessment {
            finding_id: f.id.clone(),
            verdict,
            confidence,
            checked: verdict.checked_by_default() && !plan.is_empty(),
            source,
            reason_zh: reason,
            plan,
            rejected,
            tags: vec![],
        }
    }

    fn by_rule(&self, f: &Finding, r: &CompiledRule) -> Assessment {
        let plan: Plan = r
            .rule
            .steps
            .iter()
            .filter_map(|s| resolve(*s, f).ok())
            .collect();
        let mut a = self.finish(
            f,
            r.rule.verdict,
            r.rule.confidence,
            Source::Rule(r.rule.id.clone()),
            r.rule.reason_zh.clone(),
            plan,
        );
        if let Some(c) = r.rule.checked {
            a.checked = c && !a.plan.is_empty();
        }
        a.tags = r.rule.tags.clone();
        a
    }

    pub fn assess(&self, f: &Finding) -> Assessment {
        // 1. 受保护进程：只记录，不处理
        if f.kind == ItemKind::Process {
            if let Some(t) = &f.target {
                if self.policy.is_protected_process(t) {
                    return self.finish(
                        f,
                        Verdict::Benign,
                        1.0,
                        Source::Protected,
                        "系统或安全软件进程，受保护".into(),
                        vec![],
                    );
                }
            }
        }
        // 2. 优化与卸载建议：作用于微软自带服务、签名正常的软件，所以排在白名单之前
        let env = &self.policy.env;
        if let Some(r) = self
            .rules
            .iter()
            .filter(|r| r.rule.verdict == Verdict::Tweak || f.kind == ItemKind::InstalledProgram)
            .filter(|r| r.matches(f, env))
            .max_by_key(|r| r.rule.verdict)
        {
            return self.by_rule(f, r);
        }
        // 3. 白名单
        if let Some(s) = f.signature.signer() {
            if self.pack.whitelist.trusts_signer(s) {
                return self.finish(
                    f,
                    Verdict::Benign,
                    1.0,
                    Source::Whitelist,
                    format!("可信签名：{s}"),
                    vec![],
                );
            }
        }
        if let Some(h) = &f.sha256 {
            if self.pack.whitelist.trusts_hash(h) {
                return self.finish(
                    f,
                    Verdict::Benign,
                    1.0,
                    Source::Whitelist,
                    "已知正常文件".into(),
                    vec![],
                );
            }
        }
        // 4. 规则：取判定最严重的命中（优化规则不参与威胁判定）
        if let Some(r) = self
            .rules
            .iter()
            .filter(|r| r.rule.verdict != Verdict::Tweak)
            .filter(|r| r.matches(f, env))
            .max_by_key(|r| r.rule.verdict)
        {
            return self.by_rule(f, r);
        }
        // 5. 启发式：判断是否需要云端
        let untrusted = matches!(f.signature, Signature::Unsigned | Signature::Invalid { .. });
        let writable = f
            .target
            .as_deref()
            .is_some_and(|t| env.is_user_writable_location(t));
        let extra = |k: &str| f.extra.get(k).map(String::as_str);
        // 已经禁用的条目不会再运行；系统自带的 COM 任务没有可执行文件，都不必求助
        let inert = match f.kind {
            ItemKind::ScheduledTask => {
                extra("enabled") == Some("false")
                    || (f.target.is_none() && f.location.to_lowercase().starts_with(r"\microsoft\"))
            }
            ItemKind::Service => extra("start_type") == Some("disabled"),
            _ => false,
        };
        let needs_cloud = !inert
            && match f.kind {
                ItemKind::Process | ItemKind::Module => untrusted && writable,
                ItemKind::BrowserSetting
                | ItemKind::BrowserPolicy
                | ItemKind::Proxy
                | ItemKind::Hosts
                | ItemKind::WmiSubscription
                | ItemKind::RootCert
                | ItemKind::Ifeo
                | ItemKind::AppInitDll => true,
                ItemKind::InstalledProgram => false,
                _ => untrusted || writable || f.signature == Signature::Unknown,
            };
        if needs_cloud {
            self.finish(
                f,
                Verdict::Unknown,
                0.0,
                Source::Heuristic,
                "本地规则未覆盖，需要云端分析".into(),
                vec![],
            )
        } else {
            self.finish(
                f,
                Verdict::Benign,
                0.6,
                Source::Heuristic,
                "未发现异常特征".into(),
                vec![],
            )
        }
    }

    pub fn assess_all(&self, findings: &[Finding]) -> Vec<Assessment> {
        findings.iter().map(|f| self.assess(f)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rulepack::{Whitelist, FORMAT};
    use crate::rules::{Match, Rule, Step};

    fn engine() -> Engine {
        let pack = RulePack {
            format: FORMAT,
            version: "2026.12.17-1".into(),
            created_at: String::new(),
            whitelist: Whitelist {
                signers: vec!["Microsoft Windows".into()],
                sha256: vec![],
            },
            protected: Default::default(),
            rules: vec![
                Rule {
                    id: "R-RUN-1".into(),
                    name: "推广弹窗".into(),
                    reason_zh: "弹窗新闻推广".into(),
                    verdict: Verdict::Pup,
                    confidence: 0.9,
                    matcher: Match {
                        kinds: vec![ItemKind::RunKey],
                        name_regex: Some("^PopNews$".into()),
                        ..Default::default()
                    },
                    steps: vec![Step::RemoveEntry, Step::QuarantineTarget],
                    checked: None,
                    tags: vec![],
                },
                Rule {
                    id: "R-PROC-1".into(),
                    name: "伪装系统进程".into(),
                    reason_zh: "用户目录下的 svchost.exe".into(),
                    verdict: Verdict::Malicious,
                    confidence: 0.99,
                    matcher: Match {
                        kinds: vec![ItemKind::Process],
                        target: vec![
                            r"%APPDATA%\**\svchost.exe".into(),
                            r"C:\Windows\System32\svchost.exe".into(),
                        ],
                        ..Default::default()
                    },
                    steps: vec![Step::KillProcess, Step::QuarantineTarget],
                    checked: None,
                    tags: vec![],
                },
            ],
        };
        Engine::new(pack, PathEnv::example("u")).unwrap()
    }

    fn run_entry() -> Finding {
        let mut f = Finding::new(
            ItemKind::RunKey,
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run\PopNews",
            "PopNews",
        );
        f.target = Some(r"C:\Users\u\AppData\Roaming\pop\pop.exe".into());
        f.signature = Signature::Valid {
            signer: "某网络科技".into(),
        };
        f.extra.insert(
            "reg_key".into(),
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".into(),
        );
        f.extra.insert("reg_value".into(), "PopNews".into());
        f
    }

    #[test]
    fn rule_hit_produces_plan_not_checked_for_pup() {
        let a = engine().assess(&run_entry());
        assert_eq!(a.verdict, Verdict::Pup);
        assert_eq!(a.plan.len(), 2);
        assert!(!a.checked, "推广软件默认不勾选");
    }

    #[test]
    fn whitelist_wins() {
        let mut f = run_entry();
        f.signature = Signature::Valid {
            signer: "Microsoft Windows".into(),
        };
        f.name = "SecurityHealth".into();
        assert_eq!(engine().assess(&f).verdict, Verdict::Benign);
    }

    #[test]
    fn real_system_process_never_gets_a_plan_even_if_a_rule_matches() {
        let mut f = Finding::new(ItemKind::Process, "pid:800", "svchost.exe");
        f.target = Some(r"C:\Windows\System32\svchost.exe".into());
        f.extra.insert("pid".into(), "800".into());
        let a = engine().assess(&f);
        assert_eq!(a.source, Source::Protected);
        assert!(a.plan.is_empty());
    }

    #[test]
    fn fake_svchost_is_killed_and_quarantined() {
        let mut f = Finding::new(ItemKind::Process, "pid:900", "svchost.exe");
        f.target = Some(r"C:\Users\u\AppData\Roaming\x\svchost.exe".into());
        f.signature = Signature::Unsigned;
        f.extra.insert("pid".into(), "900".into());
        let a = engine().assess(&f);
        assert_eq!(a.verdict, Verdict::Malicious);
        assert!(a.checked);
        assert!(matches!(a.plan[0], Action::KillProcess { pid: 900, .. }));
    }

    #[test]
    fn unsigned_unknown_persistence_goes_to_cloud() {
        let mut f = Finding::new(ItemKind::ScheduledTask, r"\Foo", "Foo");
        f.target = Some(r"C:\Users\u\AppData\Local\foo\foo.exe".into());
        f.signature = Signature::Unsigned;
        assert!(engine().assess(&f).needs_cloud());
    }

    #[test]
    fn disabled_and_com_entries_are_not_sent_to_cloud() {
        let com = Finding::new(ItemKind::ScheduledTask, r"\Microsoft\Windows\Shell\X", "X");
        assert_eq!(engine().assess(&com).verdict, Verdict::Benign);
        let mut off = Finding::new(ItemKind::ScheduledTask, r"\Foo", "Foo");
        off.target = Some(r"C:\Users\u\AppData\Local\foo\foo.exe".into());
        off.extra.insert("enabled".into(), "false".into());
        assert_eq!(engine().assess(&off).verdict, Verdict::Benign);
        off.extra.insert("enabled".into(), "true".into());
        assert!(engine().assess(&off).needs_cloud());
    }

    #[test]
    fn signed_program_files_entry_is_benign() {
        let mut f = Finding::new(ItemKind::RunKey, r"HKLM\...\Run\Foo", "Foo");
        f.target = Some(r"C:\Program Files\Foo\foo.exe".into());
        f.signature = Signature::Valid {
            signer: "Foo Inc.".into(),
        };
        assert_eq!(engine().assess(&f).verdict, Verdict::Benign);
    }
}

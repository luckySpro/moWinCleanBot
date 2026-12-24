//! 界面 DTO：把扫描结果、急救列表、修复会话转换成前端（app/src/types.ts）使用的扁平结构。
//! 放在协议层而不是 Tauri 外壳里，便于在任何平台上测试。

use mowin_core::boost::{Decision, Selection};
use mowin_core::engine::{Assessment, Source};
use mowin_core::model::{Finding, ItemKind, Signature, Verdict};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoostItem {
    pub pid: u32,
    pub name: String,
    pub decision: Decision,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<f32>,
    pub windowed: bool,
}

pub fn boost_items(sel: &[Selection]) -> Vec<BoostItem> {
    let mut v: Vec<BoostItem> = sel
        .iter()
        .map(|s| BoostItem {
            pid: s.pid,
            name: s.name.clone(),
            decision: s.decision,
            reason: s.reason_zh.clone(),
            path: s.path.clone(),
            cpu: s.cpu,
            windowed: s.windowed,
        })
        .collect();
    // 建议挂起的排前面，其次是需要用户决定的，不触碰的放最后
    v.sort_by_key(|b| match b.decision {
        Decision::Suspend => 0,
        Decision::Ask => 1,
        Decision::Keep => 2,
    });
    v
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanAction {
    pub kind: String,
    pub text: String,
    pub destructive: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    pub id: String,
    pub category: &'static str,
    pub name: String,
    pub location: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signer: Option<String>,
    pub verdict: Verdict,
    pub confidence: f32,
    pub source: String,
    pub reason: String,
    pub actions: Vec<PlanAction>,
    pub blocked: Vec<String>,
    pub checked: bool,
    pub protected: bool,
    /// `conflict`：会拦截/还原修复的软件；`recommended` / `optional`：优化档位。
    pub tags: Vec<String>,
}

pub fn category(k: ItemKind) -> &'static str {
    use ItemKind::*;
    match k {
        Process | Module => "process",
        RunKey | StartupFolder => "startup",
        ScheduledTask => "task",
        Service => "service",
        BrowserSetting | BrowserExtension | BrowserPolicy | Shortcut => "browser",
        Winlogon | AppInitDll | Ifeo | Proxy | Hosts | WmiSubscription => "system",
        InstalledProgram => "software",
        #[allow(unreachable_patterns)]
        _ => "other",
    }
}

fn source_text(s: &Source) -> String {
    match s {
        Source::Protected => "系统保护".into(),
        Source::Whitelist => "白名单".into(),
        Source::Rule(id) => format!("规则 {id}"),
        Source::Heuristic => "启发式".into(),
        Source::Cloud(id) => format!("云端 {id}"),
    }
}

/// 只返回需要用户关注的项目（正常项不出现在修复方案里）。
pub fn plan_items(findings: &[Finding], assessments: &[Assessment]) -> Vec<PlanItem> {
    let mut out: Vec<PlanItem> = assessments
        .iter()
        .filter(|a| a.verdict != Verdict::Benign)
        .filter_map(|a| {
            let f = findings.iter().find(|f| f.id == a.finding_id)?;
            Some(PlanItem {
                id: a.finding_id.clone(),
                category: if a.verdict == Verdict::Tweak {
                    "optimize"
                } else {
                    category(f.kind)
                },
                name: f.name.clone(),
                location: f.location.clone(),
                target: f.target.clone(),
                signer: match &f.signature {
                    Signature::Valid { signer } => Some(signer.clone()),
                    _ => None,
                },
                verdict: a.verdict,
                confidence: a.confidence,
                source: source_text(&a.source),
                reason: a.reason_zh.clone(),
                actions: a
                    .plan
                    .iter()
                    .map(|x| PlanAction {
                        kind: serde_json::to_value(x)
                            .ok()
                            .and_then(|v| v.get("action").and_then(Value::as_str).map(String::from))
                            .unwrap_or_default(),
                        text: x.describe_zh(),
                        destructive: x.is_destructive(),
                    })
                    .collect(),
                blocked: a
                    .rejected
                    .iter()
                    .map(|(x, why)| format!("{}（{why}）", x.describe_zh()))
                    .collect(),
                checked: a.checked && !a.plan.is_empty(),
                protected: matches!(a.source, Source::Protected) || !a.rejected.is_empty(),
                tags: a.tags.clone(),
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.verdict
            .cmp(&a.verdict)
            .then(b.confidence.total_cmp(&a.confidence))
    });
    out
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEntry {
    pub text: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub undoable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub label: String,
    pub created_at: String,
    pub restore_point: Option<bool>,
    pub entries: Vec<SessionEntry>,
    /// 本次撤销中失败的条目说明。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

/// 修复会话（mowin-remedy::journal::Session 的 JSON）→ 界面结构。
pub fn session(v: &Value) -> Option<Session> {
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(String::from);
    let entries = v
        .get("entries")?
        .as_array()?
        .iter()
        .map(|e| {
            let status = e
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("failed")
                .to_string();
            let text = e
                .get("action")
                .and_then(|a| serde_json::from_value::<mowin_core::Action>(a.clone()).ok())
                .map(|a| a.describe_zh())
                .unwrap_or_else(|| "未知动作".into());
            SessionEntry {
                // 结束进程、打开卸载程序这类没法撤销，不给撤销按钮
                undoable: status == "done"
                    && e.get("undo").is_some_and(|u| {
                        !u.is_null()
                            && u.get("type").and_then(Value::as_str) != Some("irreversible")
                    }),
                reason: e.get("reason").and_then(Value::as_str).map(String::from),
                text,
                status,
            }
        })
        .collect();
    Some(Session {
        id: s("id")?,
        label: s("label").unwrap_or_default(),
        created_at: s("created_at").unwrap_or_default(),
        restore_point: v.get("restore_point").and_then(Value::as_bool),
        entries,
        errors: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mowin_core::Action;
    use serde_json::json;

    #[test]
    fn plan_hides_benign_and_sorts_by_verdict() {
        let mut f1 = Finding::new(ItemKind::RunKey, r"HKCU\Run\A", "A");
        f1.signature = Signature::Valid { signer: "X".into() };
        let f2 = Finding::new(ItemKind::ScheduledTask, r"\Evil", "Evil");
        let f3 = Finding::new(ItemKind::Service, "Ok", "Ok");
        let mk = |f: &Finding, v: Verdict, plan: Vec<Action>| Assessment {
            finding_id: f.id.clone(),
            verdict: v,
            confidence: 0.9,
            source: Source::Rule("R1".into()),
            reason_zh: "原因".into(),
            plan,
            rejected: vec![],
            checked: v.checked_by_default(),
            tags: vec![],
        };
        let a = vec![
            mk(
                &f1,
                Verdict::Pup,
                vec![Action::DeleteRegValue {
                    key: r"HKCU\Run".into(),
                    value: "A".into(),
                }],
            ),
            mk(
                &f2,
                Verdict::Malicious,
                vec![Action::DisableTask {
                    path: r"\Evil".into(),
                }],
            ),
            mk(&f3, Verdict::Benign, vec![]),
        ];
        let p = plan_items(&[f1, f2, f3], &a);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].name, "Evil");
        assert_eq!(p[0].category, "task");
        assert!(p[0].checked);
        assert_eq!(p[0].actions[0].kind, "disable_task");
        assert_eq!(p[1].signer.as_deref(), Some("X"));
        assert!(p[1].actions[0].destructive);
        let js = serde_json::to_value(&p[0]).unwrap();
        assert!(js.get("location").is_some() && js.get("verdict") == Some(&json!("malicious")));
    }

    #[test]
    fn session_from_journal_json() {
        let v = json!({
            "id": "s1", "label": "修复", "created_at": "2026-12-17T01:00:00Z", "restore_point": true, "notes": [],
            "entries": [
                {"action": {"action": "disable_task", "path": "\\Evil"}, "status": "done", "undo": {"kind": "x"}},
                {"action": {"action": "reset_proxy"}, "status": "failed", "reason": "拒绝访问", "undo": null},
                {"action": {"action": "kill_process", "pid": 1, "image": "a.exe"}, "status": "done", "undo": {"type": "irreversible", "note": "x"}}
            ]
        });
        let s = session(&v).unwrap();
        assert_eq!(s.entries.len(), 3);
        assert!(s.entries[0].undoable);
        assert!(!s.entries[2].undoable, "结束进程不能撤销");
        assert_eq!(s.entries[1].reason.as_deref(), Some("拒绝访问"));
        assert!(!s.entries[1].undoable);
        assert!(serde_json::to_value(&s).unwrap().get("createdAt").is_some());
    }
}

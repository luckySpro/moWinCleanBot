//! 急救提速：选出可以先「挂起」的后台进程（PLAN §3）。纯函数，可测试。

use crate::model::Signature;
use crate::rulepack::Whitelist;
use crate::safety::SafetyPolicy;
use serde::{Deserialize, Serialize};

/// 选择所需的进程事实，由平台层采集。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcFacts {
    pub pid: u32,
    pub name: String,
    pub path: Option<String>,
    pub signature: Signature,
    /// 有可见顶层窗口：用户正在使用，默认保护。
    pub has_visible_window: bool,
    /// 由 services.exe 启动（系统服务进程）。
    pub is_service: bool,
    /// 最近 CPU 占用（百分比，可选）。
    pub cpu: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// 挂起（默认勾选）。
    Suspend,
    /// 列出给用户选择，默认不勾选。
    Ask,
    /// 不触碰。
    Keep,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Selection {
    pub pid: u32,
    pub name: String,
    pub decision: Decision,
    pub reason_zh: String,
    /// 映像路径，界面用它匹配「我信任的程序」。
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub windowed: bool,
    #[serde(default)]
    pub cpu: Option<f32>,
}

pub fn select(procs: &[ProcFacts], whitelist: &Whitelist, policy: &SafetyPolicy) -> Vec<Selection> {
    procs
        .iter()
        .map(|p| {
            let (decision, reason) = decide(p, whitelist, policy);
            Selection {
                pid: p.pid,
                name: p.name.clone(),
                decision,
                reason_zh: reason.into(),
                path: p.path.clone(),
                windowed: p.has_visible_window,
                cpu: p.cpu,
            }
        })
        .collect()
}

fn decide(p: &ProcFacts, wl: &Whitelist, policy: &SafetyPolicy) -> (Decision, &'static str) {
    let Some(path) = p.path.as_deref() else {
        // 读不到路径的多半是受保护的系统进程
        return (Decision::Keep, "无法读取映像路径（受保护进程）");
    };
    if p.pid <= 4 || policy.is_protected_process(path) {
        return (Decision::Keep, "系统或安全软件进程");
    }
    let trusted = p.signature.signer().is_some_and(|s| wl.trusts_signer(s));
    if trusted {
        return (Decision::Keep, "可信厂商签名");
    }
    if p.has_visible_window {
        return (Decision::Ask, "你正在使用的程序，默认不动");
    }
    let untrusted_sig = matches!(p.signature, Signature::Unsigned | Signature::Invalid { .. });
    if untrusted_sig {
        return (Decision::Suspend, "后台运行且没有有效签名");
    }
    if p.is_service {
        return (Decision::Ask, "已签名的系统服务，挂起可能影响网络或外设");
    }
    if p.signature == Signature::Unknown {
        // 没能查到签名（文件被占用、已删除等）时不自动冻住，以免误伤
        return (Decision::Ask, "没能核实签名，由你决定");
    }
    // 有正规签名的后台软件（托盘里的聊天软件、输入法、网盘……）不自动冻住，列出来让用户点
    (Decision::Ask, "有签名的后台软件，可能是你自己装的")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::normalize::PathEnv;

    fn p(pid: u32, path: &str, sig: Signature) -> ProcFacts {
        ProcFacts {
            pid,
            name: path.rsplit('\\').next().unwrap().into(),
            path: Some(path.into()),
            signature: sig,
            has_visible_window: false,
            is_service: false,
            cpu: None,
        }
    }

    #[test]
    fn decisions() {
        let policy = SafetyPolicy::new(PathEnv::example("u"));
        let wl = Whitelist {
            signers: vec!["Microsoft Windows".into()],
            sha256: vec![],
        };
        let valid = |s: &str| Signature::Valid { signer: s.into() };
        let mut word = p(
            10,
            r"C:\Program Files\Office\winword.exe",
            valid("Kingsoft"),
        );
        word.has_visible_window = true;
        let mut vpn = p(11, r"C:\Program Files\VPN\vpnsvc.exe", valid("VPN Inc"));
        vpn.is_service = true;
        let procs = vec![
            p(4, "System", Signature::Unknown),
            p(
                500,
                r"C:\Windows\System32\svchost.exe",
                valid("Microsoft Windows"),
            ),
            p(
                600,
                r"C:\Users\u\AppData\Roaming\kx8\run.exe",
                Signature::Unsigned,
            ),
            p(
                700,
                r"C:\Program Files\Huorong\Sysdiag\bin\HipsDaemon.exe",
                valid("Beijing Huorong"),
            ),
            p(
                800,
                r"C:\Program Files (x86)\Tool\updater.exe",
                valid("Some Tool Ltd"),
            ),
            word,
            vpn,
            ProcFacts {
                path: None,
                ..p(900, "x", Signature::Unknown)
            },
        ];
        let d: Vec<Decision> = select(&procs, &wl, &policy)
            .into_iter()
            .map(|s| s.decision)
            .collect();
        use Decision::*;
        assert_eq!(d, vec![Keep, Keep, Suspend, Keep, Ask, Ask, Ask, Keep]);
    }
}

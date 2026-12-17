//! 校验仓库内置的开发规则包：签名有效、规则可编译、典型样本判定正确。
//! 修改 rules/*.toml 后运行 `cargo run -p mowin-rulepack -- build rules <版本> rules/builtin.dev.json --dev` 重新生成。

use mowin_core::model::{Finding, ItemKind, Signature, Verdict};
use mowin_core::normalize::PathEnv;
use mowin_core::rulepack::{verifying_key_from_b64, SignedRulePack};
use mowin_core::{Action, Engine};

const DEV_PUB: &str = "KaNH/BvgyVCHBgWWcnSfnGgf51jJ92xkLJJmjSNrdPI=";

fn engine() -> Engine {
    let signed: SignedRulePack =
        serde_json::from_str(include_str!("../../../rules/builtin.dev.json")).unwrap();
    let pack = signed
        .verify(&verifying_key_from_b64(DEV_PUB).unwrap(), None)
        .unwrap();
    Engine::new(pack, PathEnv::example("u")).unwrap()
}

#[test]
fn fake_microsoft_task() {
    let mut f = Finding::new(
        ItemKind::ScheduledTask,
        r"\Microsoft\Windows\UpdateSvcX",
        "UpdateSvcX",
    );
    f.target = Some(r"C:\Users\u\AppData\Roaming\kx8\run.exe".into());
    f.signature = Signature::Unsigned;
    f.extra.insert("trigger".into(), "every_30m".into());
    let a = engine().assess(&f);
    assert_eq!(a.verdict, Verdict::Malicious);
    assert!(a.plan.contains(&Action::DisableTask {
        path: f.location.clone()
    }));
    assert!(a.checked);
}

#[test]
fn shortcut_with_url_is_pup() {
    let mut f = Finding::new(
        ItemKind::Shortcut,
        r"C:\Users\Public\Desktop\Google Chrome.lnk",
        "Google Chrome",
    );
    f.extra
        .insert("appended_url".into(), "https://hao.example.com/".into());
    let a = engine().assess(&f);
    assert_eq!(a.verdict, Verdict::Pup);
    assert!(matches!(a.plan[0], Action::FixShortcutArgs { .. }));
    assert!(!a.checked);
}

#[test]
fn hosts_blocking_security_vendor() {
    let mut f = Finding::new(ItemKind::Hosts, "hosts:12", "update.microsoft.com");
    f.extra.insert("host".into(), "update.microsoft.com".into());
    f.extra
        .insert("line".into(), "127.0.0.1 update.microsoft.com".into());
    assert_eq!(engine().assess(&f).verdict, Verdict::Malicious);
}

#[test]
fn microsoft_signed_task_is_whitelisted() {
    let mut f = Finding::new(
        ItemKind::ScheduledTask,
        r"\Microsoft\Windows\Defrag\ScheduledDefrag",
        "ScheduledDefrag",
    );
    f.target = Some(r"C:\Windows\System32\defrag.exe".into());
    f.signature = Signature::Valid {
        signer: "Microsoft Windows".into(),
    };
    assert_eq!(engine().assess(&f).verdict, Verdict::Benign);
}

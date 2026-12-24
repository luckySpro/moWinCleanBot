//! 校验仓库内置的开发规则包：签名有效、规则可编译、典型样本判定正确。
//! 修改 rules/*.toml 后运行 `cargo run -p mowin-rulepack -- build rules <版本> rules/builtin.dev.json --dev` 重新生成。

use mowin_core::model::{Finding, ItemKind, Signature, Verdict};
use mowin_core::normalize::PathEnv;
use mowin_core::rulepack::{verifying_key_from_b64, SignedRulePack};
use mowin_core::{Action, Engine};

const DEV_PUB: &str = "KaNH/BvgyVCHBgWWcnSfnGgf51jJ92xkLJJmjSNrdPI=";

fn builtin_pack() -> mowin_core::rulepack::RulePack {
    let signed: SignedRulePack =
        serde_json::from_str(include_str!("../../../rules/builtin.dev.json")).unwrap();
    signed
        .verify(&verifying_key_from_b64(DEV_PUB).unwrap(), None)
        .unwrap()
}

fn engine() -> Engine {
    Engine::new(builtin_pack(), PathEnv::example("u")).unwrap()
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
    // 用 hosts 屏蔽广告域名不是劫持，不能默认勾选删除
    for h in ["mi.gdt.qq.com", "reset.example.com", "savgames.com"] {
        f.extra.insert("host".into(), h.into());
        assert_ne!(engine().assess(&f).verdict, Verdict::Malicious, "{h}");
    }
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

fn service(name: &str, start: &str) -> Finding {
    let mut f = Finding::new(ItemKind::Service, format!("service:{name}"), name);
    f.target = Some(r"C:\Windows\System32\svchost.exe".into());
    f.signature = Signature::Valid {
        signer: "Microsoft Windows".into(),
    };
    f.extra.insert("service_name".into(), name.into());
    f.extra.insert("start_type".into(), start.into());
    f
}

#[test]
fn telemetry_service_is_tweak_even_though_microsoft_signed() {
    let a = engine().assess(&service("DiagTrack", "auto"));
    assert_eq!(a.verdict, Verdict::Tweak);
    assert!(a.checked);
    assert!(a.tags.contains(&"recommended".to_string()));
    assert!(matches!(&a.plan[0], Action::SetServiceManual { name } if name == "DiagTrack"));
    // 已经是手动的不再提示
    assert_eq!(
        engine().assess(&service("DiagTrack", "manual")).verdict,
        Verdict::Benign
    );
    // 按需项默认不勾选
    let s = engine().assess(&service("SysMain", "auto"));
    assert_eq!(s.verdict, Verdict::Tweak);
    assert!(!s.checked);
}

#[test]
fn tweak_rules_never_touch_protected_services() {
    let e = engine();
    for r in builtin_pack()
        .rules
        .iter()
        .filter(|r| r.verdict == Verdict::Tweak)
    {
        let name = r.matcher.location[0].trim_start_matches("service:");
        assert!(!e.policy.is_protected_service(name), "{name} 是受保护服务");
        let a = e.assess(&service(name, "auto"));
        assert!(a.rejected.is_empty() && !a.plan.is_empty(), "{name}");
    }
}

#[test]
fn bundleware_gets_uninstall_suggestion_and_conflict_tag() {
    let mut f = Finding::new(
        ItemKind::InstalledProgram,
        r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\360安全卫士",
        "360安全卫士",
    );
    f.signature = Signature::Valid {
        signer: "Beijing Qihu Technology Co., Ltd.".into(),
    };
    let a = engine().assess(&f);
    assert_eq!(a.verdict, Verdict::Pup);
    assert!(!a.checked, "卸载必须由用户主动勾选");
    assert!(a.tags.contains(&"conflict".to_string()));
    assert!(matches!(&a.plan[0], Action::RunUninstaller { .. }));
    // 普通软件不提示
    let ok = Finding::new(
        ItemKind::InstalledProgram,
        r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall\7-Zip",
        "7-Zip 24.08 (x64)",
    );
    assert_eq!(engine().assess(&ok).verdict, Verdict::Benign);
}

#[test]
fn uninstaller_key_must_be_an_uninstall_entry() {
    let e = engine();
    let bad = Action::RunUninstaller {
        key: r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run".into(),
        display_name: "x".into(),
    };
    assert!(e.policy.check(&bad).is_err());
    let nested = Action::RunUninstaller {
        key: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\a\b".into(),
        display_name: "x".into(),
    };
    assert!(e.policy.check(&nested).is_err());
}

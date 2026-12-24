//! 执行 → 撤销后系统状态必须与执行前完全一致。

use mowin_core::action::BrowserSetting;
use mowin_core::normalize::PathEnv;
use mowin_core::{Action, SafetyPolicy};
use mowin_remedy::fake::{sha, FakeOps, ProcState};
use mowin_remedy::journal::EntryStatus;
use mowin_remedy::Executor;
use std::path::PathBuf;

const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const EVIL: &str = r"C:\Users\u\AppData\Roaming\kx8\run.exe";
const HOSTS: &str = r"C:\Windows\System32\drivers\etc\hosts";
const PREFS: &str = r"C:\prefs\chrome\Default\Preferences";

fn world() -> FakeOps {
    let mut o = FakeOps::default();
    o.procs.insert(100, ProcState::Running);
    o.procs.insert(200, ProcState::Running);
    o.reg.insert(
        (RUN.to_lowercase(), "popnews".into()),
        (1, b"C:\\pop.exe".to_vec()),
    );
    let is = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings".to_lowercase();
    o.reg.insert(
        (is.clone(), "proxyenable".into()),
        (4, 1u32.to_le_bytes().to_vec()),
    );
    o.reg.insert(
        (is.clone(), "proxyserver".into()),
        (1, b"127.0.0.1:8888".to_vec()),
    );
    o.reg.insert(
        (is, "autoconfigurl".into()),
        (1, b"http://pac.example/x.pac".to_vec()),
    );
    o.tasks
        .insert(r"\Foo\Spam".into(), (true, b"<Task/>".to_vec()));
    o.tasks.insert(
        r"\Microsoft\Windows\UpdateSvcX".into(),
        (true, b"<Task/>".to_vec()),
    );
    o.services.insert("DriverBoostSvc".into(), 2);
    o.files.insert(EVIL.into(), b"MZ evil".to_vec());
    o.files.insert(
        HOSTS.into(),
        b"127.0.0.1 localhost\r\n0.0.0.0 update.microsoft.com\r\n".to_vec(),
    );
    o.files.insert(
        PREFS.into(),
        br#"{"homepage":"https://hao.example.com","homepage_is_newtabpage":false}"#.to_vec(),
    );
    o
}

fn snapshot(o: &FakeOps) -> String {
    let mut files: Vec<_> = o
        .files
        .iter()
        .filter(|(k, _)| !k.contains("Journal"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    files.sort();
    let mut reg: Vec<_> = o.reg.iter().collect();
    reg.sort();
    let mut tasks: Vec<_> = o.tasks.iter().collect();
    tasks.sort();
    let mut procs: Vec<_> = o
        .procs
        .iter()
        .filter(|(_, s)| **s != ProcState::Killed)
        .map(|(p, s)| format!("{p}:{s:?}"))
        .collect();
    procs.sort();
    format!("{files:?}{reg:?}{tasks:?}{:?}{procs:?}", o.services)
}

fn plan() -> Vec<Action> {
    vec![
        Action::SuspendProcess {
            pid: 100,
            image: r"C:\x\a.exe".into(),
        },
        Action::DeleteRegValue {
            key: RUN.into(),
            value: "PopNews".into(),
        },
        Action::DeleteTask {
            path: r"\Foo\Spam".into(),
        },
        Action::DisableTask {
            path: r"\Microsoft\Windows\UpdateSvcX".into(),
        },
        Action::DisableService {
            name: "DriverBoostSvc".into(),
        },
        Action::QuarantineFile {
            path: EVIL.into(),
            expect_sha256: Some(sha(b"MZ evil")),
        },
        Action::RestoreHostsEntry {
            line: "0.0.0.0 update.microsoft.com".into(),
        },
        Action::ResetBrowserSetting {
            browser: "chrome".into(),
            profile: "Default".into(),
            setting: BrowserSetting::Homepage,
        },
        Action::ResetProxy,
    ]
}

macro_rules! exec {
    ($o:expr, $p:expr) => {
        Executor {
            ops: &mut $o,
            policy: &$p,
            quarantine_dir: PathBuf::from(r"C:\ProgramData\moCleanBot\Quarantine"),
            journal_dir: PathBuf::from(r"C:\ProgramData\moCleanBot\Journal"),
        }
    };
}

#[test]
fn run_then_undo_restores_everything() {
    let policy = SafetyPolicy::new(PathEnv::example("u"));
    let mut o = world();
    let before = snapshot(&o);
    let mut s = exec!(o, policy).run("测试修复", plan(), true);

    assert_eq!(s.restore_point, Some(true));
    assert_eq!(s.count(|x| *x == EntryStatus::Done), 9, "{:#?}", s.entries);
    assert_eq!(o.procs[&100], ProcState::Suspended);
    assert!(!o.files.contains_key(EVIL), "原文件已移走");
    assert!(
        o.files.keys().any(|k| k.contains("Quarantine")),
        "隔离区有文件"
    );
    assert!(!String::from_utf8_lossy(&o.files[HOSTS]).contains("update.microsoft.com"));
    assert!(!String::from_utf8_lossy(&o.files[PREFS]).contains("hao.example.com"));
    assert_eq!(o.services["DriverBoostSvc"], 4);
    assert!(
        o.files.keys().any(|k| k.contains("Journal")),
        "撤销日志已落盘"
    );
    assert_ne!(snapshot(&o), before);

    let errors = exec!(o, policy).undo(&mut s);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(snapshot(&o), before, "撤销后状态与修复前一致");
    assert_eq!(s.count(|x| *x == EntryStatus::Undone), 9);
}

#[test]
fn unsafe_or_stale_actions_are_not_executed() {
    let policy = SafetyPolicy::new(PathEnv::example("u"));
    let mut o = world();
    let s = exec!(o, policy).run(
        "不安全",
        vec![
            Action::KillProcess {
                pid: 200,
                image: r"C:\Windows\System32\lsass.exe".into(),
            },
            Action::DeleteTask {
                path: r"\Microsoft\Windows\UpdateSvcX".into(),
            },
            Action::QuarantineFile {
                path: EVIL.into(),
                expect_sha256: Some("deadbeef".into()),
            },
        ],
        false,
    );
    assert!(matches!(s.entries[0].status, EntryStatus::Skipped { .. }));
    assert!(matches!(s.entries[1].status, EntryStatus::Skipped { .. }));
    assert!(
        matches!(s.entries[2].status, EntryStatus::Failed { .. }),
        "哈希不一致不隔离"
    );
    assert_eq!(o.procs[&200], ProcState::Running);
    assert!(o.files.contains_key(EVIL));
}

#[test]
fn browser_must_be_closed_and_restore_point_failure_is_noted() {
    let policy = SafetyPolicy::new(PathEnv::example("u"));
    let mut o = world();
    o.browsers_running.insert("chrome".into());
    o.restore_point_fails = true;
    let s = exec!(o, policy).run(
        "浏览器",
        vec![Action::ResetBrowserSetting {
            browser: "chrome".into(),
            profile: "Default".into(),
            setting: BrowserSetting::Homepage,
        }],
        true,
    );
    assert_eq!(s.restore_point, Some(false));
    assert_eq!(s.notes.len(), 1);
    assert!(
        matches!(&s.entries[0].status, EntryStatus::Failed { reason } if reason.contains("关闭"))
    );
}

#[test]
fn single_entry_undo_and_kill_is_irreversible() {
    let policy = SafetyPolicy::new(PathEnv::example("u"));
    let mut o = world();
    let mut s = exec!(o, policy).run(
        "单条",
        vec![
            Action::KillProcess {
                pid: 100,
                image: r"C:\Users\u\AppData\Roaming\x\svchost.exe".into(),
            },
            Action::DeleteRegValue {
                key: RUN.into(),
                value: "PopNews".into(),
            },
        ],
        false,
    );
    assert!(
        exec!(o, policy).undo_entry(&mut s, 0).is_err(),
        "结束进程无法撤销"
    );
    exec!(o, policy).undo_entry(&mut s, 1).unwrap();
    assert!(o.reg.contains_key(&(RUN.to_lowercase(), "popnews".into())));
    assert!(
        exec!(o, policy).undo(&mut s).is_empty(),
        "整体撤销时跳过不可撤销的条目，不报错"
    );
}

#[test]
fn reused_pid_is_not_killed() {
    let policy = SafetyPolicy::new(PathEnv::example("u"));
    let mut o = world();
    o.images
        .insert(100, r"C:\Program Files\Office\winword.exe".into());
    let s = exec!(o, policy).run(
        "PID 复用",
        vec![Action::KillProcess {
            pid: 100,
            image: r"C:\Users\u\AppData\Roaming\x\svchost.exe".into(),
        }],
        false,
    );
    assert!(matches!(s.entries[0].status, EntryStatus::Failed { .. }));
    assert_eq!(o.procs[&100], ProcState::Running);
}

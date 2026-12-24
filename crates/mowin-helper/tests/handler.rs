use mowin_core::boost::{Decision, ProcFacts};
use mowin_core::model::{Finding, ItemKind, Signature, Verdict};
use mowin_core::normalize::PathEnv;
use mowin_core::rulepack::{verifying_key_from_b64, SignedRulePack};
use mowin_core::{Action, Engine};
use mowin_helper::{Config, Flow, Handler, Platform};
use mowin_proto::ipc::{ErrorCode, Event, Request, PROTOCOL};
use mowin_proto::ResultBody;
use mowin_remedy::fake::{FakeOps, ProcState};

const DEV_PUB: &str = "KaNH/BvgyVCHBgWWcnSfnGgf51jJ92xkLJJmjSNrdPI=";
const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

struct FakePlatform;
impl Platform for FakePlatform {
    fn process_facts(&mut self) -> Vec<ProcFacts> {
        let p = |pid, path: &str, sig| ProcFacts {
            pid,
            name: path.rsplit('\\').next().unwrap().into(),
            path: Some(path.into()),
            signature: sig,
            has_visible_window: false,
            is_service: false,
            cpu: None,
        };
        vec![
            p(
                500,
                r"C:\Windows\System32\svchost.exe",
                Signature::Valid {
                    signer: "Microsoft Windows".into(),
                },
            ),
            p(
                600,
                r"C:\Users\u\AppData\Roaming\kx8\run.exe",
                Signature::Unsigned,
            ),
        ]
    }
    fn scan(&mut self, progress: &mut dyn FnMut(&str, usize)) -> Vec<Finding> {
        progress("启动项", 1);
        let mut f = Finding::new(ItemKind::RunKey, format!(r"{RUN}\Tmp"), "Tmp");
        f.target = Some(r"C:\Users\u\AppData\Local\Temp\x\a.exe".into());
        f.signature = Signature::Unsigned;
        f.extra.insert("reg_key".into(), RUN.into());
        f.extra.insert("reg_value".into(), "Tmp".into());
        let mut g = Finding::new(ItemKind::RunKey, format!(r"{RUN}\Novel"), "Novel");
        g.target = Some(r"C:\Users\u\AppData\Roaming\novel\n.exe".into());
        g.signature = Signature::Unsigned;
        g.extra.insert("reg_key".into(), RUN.into());
        g.extra.insert("reg_value".into(), "Novel".into());
        vec![f, g]
    }
}

fn handler() -> Handler<FakeOps, FakePlatform> {
    let signed: SignedRulePack =
        serde_json::from_str(include_str!("../../../rules/builtin.dev.json")).unwrap();
    let pack = signed
        .verify(&verifying_key_from_b64(DEV_PUB).unwrap(), None)
        .unwrap();
    let engine = Engine::new(pack, PathEnv::example("u")).unwrap();
    let mut ops = FakeOps::default();
    ops.procs.insert(500, ProcState::Running);
    ops.procs.insert(600, ProcState::Running);
    ops.reg
        .insert((RUN.to_lowercase(), "tmp".into()), (1, b"x".to_vec()));
    ops.reg
        .insert((RUN.to_lowercase(), "novel".into()), (1, b"y".to_vec()));
    ops.files.insert(
        r"C:\Users\u\AppData\Local\Temp\x\a.exe".into(),
        b"MZ".to_vec(),
    );
    let cfg = Config {
        token: "secret-token".into(),
        helper_version: "0.1.0".into(),
        data_dir: r"C:\ProgramData\moCleanBot".into(),
        cloud_pubkey: DEV_PUB.into(),
    };
    Handler::new(engine, ops, FakePlatform, cfg)
}

fn call(h: &mut Handler<FakeOps, FakePlatform>, r: Request) -> (Flow, Vec<Event>) {
    let mut ev = vec![];
    let flow = h.handle(r, &mut |e| ev.push(e));
    (flow, ev)
}

fn hello(token: &str, ver: &str) -> Request {
    Request::Hello {
        token: token.into(),
        app_version: ver.into(),
        protocol: PROTOCOL,
    }
}

#[test]
fn rejects_without_valid_token() {
    let mut h = handler();
    let (f, ev) = call(&mut h, Request::BoostPlan);
    assert_eq!(f, Flow::Stop);
    assert!(matches!(
        ev[0],
        Event::Error {
            code: ErrorCode::Unauthorized,
            ..
        }
    ));
    let mut h = handler();
    let (f, _) = call(&mut h, hello("wrong", "0.1.0"));
    assert_eq!(f, Flow::Stop);
}

#[test]
fn version_mismatch_blocks_mutations() {
    let mut h = handler();
    call(&mut h, hello("secret-token", "0.0.9"));
    call(&mut h, Request::BoostPlan);
    let (_, ev) = call(&mut h, Request::Suspend { pids: vec![600] });
    assert!(matches!(
        ev[0],
        Event::Error {
            code: ErrorCode::VersionMismatch,
            ..
        }
    ));
    assert_eq!(h.ops.procs[&600], ProcState::Running);
}

#[test]
fn boost_suspend_only_eligible_and_resume_all() {
    let mut h = handler();
    call(&mut h, hello("secret-token", "0.1.0"));
    let (_, ev) = call(&mut h, Request::BoostPlan);
    let Event::BoostPlan { selections } = &ev[0] else {
        panic!()
    };
    assert_eq!(
        selections.iter().find(|s| s.pid == 600).unwrap().decision,
        Decision::Suspend
    );
    let (_, ev) = call(
        &mut h,
        Request::Suspend {
            pids: vec![500, 600, 999],
        },
    );
    let Event::ProcessResult { ok, failed } = &ev[0] else {
        panic!()
    };
    assert_eq!(ok, &vec![600]);
    assert_eq!(failed.len(), 2, "系统进程和未知 pid 都不能挂起");
    assert_eq!(h.ops.procs[&500], ProcState::Running);
    call(&mut h, Request::Resume { pids: vec![] });
    assert_eq!(h.ops.procs[&600], ProcState::Running);
}

#[test]
fn execute_only_actions_from_assessments_and_cloud() {
    let mut h = handler();
    call(&mut h, hello("secret-token", "0.1.0"));
    let (_, ev) = call(&mut h, Request::Scan);
    assert!(matches!(ev[0], Event::Progress { .. }));
    let Event::ScanResult {
        assessments,
        findings,
    } = &ev[1]
    else {
        panic!()
    };
    let tmp = assessments
        .iter()
        .find(|a| a.finding_id.contains(r"\tmp"))
        .unwrap();
    assert_eq!(tmp.verdict, Verdict::Malicious);
    let novel = assessments
        .iter()
        .find(|a| a.finding_id.contains("novel"))
        .unwrap();
    assert!(novel.needs_cloud());

    // 注入未出现在方案里的动作 → 拒绝
    let injected = Action::DeleteRegValue {
        key: RUN.into(),
        value: "Novel".into(),
    };
    let (_, ev) = call(
        &mut h,
        Request::Execute {
            label: "x".into(),
            actions: vec![injected.clone()],
            restore_point: false,
        },
    );
    assert!(matches!(
        ev[0],
        Event::Error {
            code: ErrorCode::BadRequest,
            ..
        }
    ));

    // 云端签名的处理方法经助手验签后，动作才被允许（开发期用开发密钥签名）
    let nf = findings.iter().find(|f| f.name == "Novel").unwrap();
    let key = dev_signing_key();
    let body = ResultBody {
        item_id: nf.id.clone(),
        fingerprint: nf.fingerprint(),
        device_id: "dev-1".into(),
        verdict: Verdict::Malicious,
        confidence: 0.9,
        explain_zh: "AI：推广守护".into(),
        source: "ai:job-1".into(),
        plan: vec![injected.clone()],
        preconditions: vec![],
        expires_at: 10_000,
    };
    let (_, ev) = call(
        &mut h,
        Request::AcceptCloud {
            device_id: "dev-1".into(),
            now_unix: 1_000,
            results: vec![body.sign(&key, "dev")],
        },
    );
    let Event::CloudAccepted {
        assessments,
        rejected,
    } = &ev[0]
    else {
        panic!()
    };
    assert_eq!((assessments.len(), rejected.len()), (1, 0));

    let mut actions = tmp.plan.clone();
    actions.push(injected);
    let (_, ev) = call(
        &mut h,
        Request::Execute {
            label: "修复".into(),
            actions,
            restore_point: true,
        },
    );
    let Event::Session { session, .. } = &ev[0] else {
        panic!("{ev:?}")
    };
    let id = session["id"].as_str().unwrap().to_string();
    assert!(!h.ops.reg.contains_key(&(RUN.to_lowercase(), "tmp".into())));
    assert!(!h
        .ops
        .reg
        .contains_key(&(RUN.to_lowercase(), "novel".into())));

    // 撤销失败时也只能回一个事件，否则界面后面每个请求的应答都会错位
    let undo = |id: &str| Request::Undo {
        session_id: id.into(),
        index: None,
    };
    h.ops.files.retain(|k, _| !k.contains("Quarantine"));
    let (_, ev) = call(&mut h, undo(&id));
    assert_eq!(ev.len(), 1, "{ev:?}");
    assert!(matches!(&ev[0], Event::Session { errors, .. } if errors.len() == 1));
    assert!(h.ops.reg.contains_key(&(RUN.to_lowercase(), "tmp".into())));
    let (_, ev) = call(&mut h, Request::ListSessions);
    let Event::Sessions { sessions } = &ev[0] else {
        panic!()
    };
    assert_eq!(sessions[0].undone, 2);
}

fn dev_signing_key() -> ed25519_dalek::SigningKey {
    use sha2::{Digest, Sha256};
    let seed: [u8; 32] = Sha256::digest(b"mocleanbot-dev-rulepack-key-INSECURE").into();
    ed25519_dalek::SigningKey::from_bytes(&seed)
}

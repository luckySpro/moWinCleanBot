//! 提权助手的请求处理（与传输无关，可在任何平台测试）。
//!
//! 安全要点：
//! - 只有携带正确一次性令牌的 `Hello` 之后才处理其他请求；版本不一致时拒绝一切会改动系统的请求。
//! - `Execute` 只接受「本次扫描的判定」或「助手自己验签过的云端结果」中出现过的动作，界面无法注入任意动作。
//! - 挂起/恢复只针对急救候选列表中、且未被标记为「不触碰」的进程。
//! - 每个动作执行前仍由 `SafetyPolicy` 再检查一遍（见 mowin-remedy）。

#[cfg(windows)]
pub mod pipe;

/// 规则包与云端结果验签公钥：发行构建由 CI 通过环境变量注入正式公钥，开发构建使用开发密钥。
pub const PUBKEY: &str = match option_env!("MOWIN_RULEPACK_PUBKEY") {
    Some(k) => k,
    None => "KaNH/BvgyVCHBgWWcnSfnGgf51jJ92xkLJJmjSNrdPI=",
};

/// 内置规则包。
pub const BUILTIN_RULEPACK: &str = include_str!("../../../rules/builtin.dev.json");

use mowin_core::boost::{self, Decision, ProcFacts, Selection};
use mowin_core::engine::Assessment;
use mowin_core::model::Finding;
use mowin_core::rulepack::verifying_key_from_b64;
use mowin_core::{Action, Engine};
use mowin_proto::ipc::{ErrorCode, Event, Request, SessionSummary, PROTOCOL};
use mowin_remedy::journal::{EntryStatus, Session};
use mowin_remedy::{Executor, SystemOps};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// 扫描与进程事实的来源。
pub trait Platform {
    fn process_facts(&mut self) -> Vec<ProcFacts>;
    fn scan(&mut self, progress: &mut dyn FnMut(&str, usize)) -> Vec<Finding>;
}

pub struct Config {
    pub token: String,
    pub helper_version: String,
    pub data_dir: PathBuf,
    /// 云端结果验签公钥（base64）。
    pub cloud_pubkey: String,
}

pub struct Handler<S: SystemOps, P: Platform> {
    pub engine: Engine,
    pub ops: S,
    pub platform: P,
    cfg: Config,
    authed: bool,
    version_ok: bool,
    boost: Vec<Selection>,
    suspended: HashSet<u32>,
    findings: HashMap<String, Finding>,
    allowed: HashSet<String>,
    sessions: HashMap<String, Session>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Stop,
}

fn key(a: &Action) -> String {
    serde_json::to_string(a).unwrap_or_default()
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

impl<S: SystemOps, P: Platform> Handler<S, P> {
    pub fn new(engine: Engine, ops: S, platform: P, cfg: Config) -> Self {
        Handler {
            engine,
            ops,
            platform,
            cfg,
            authed: false,
            version_ok: false,
            boost: vec![],
            suspended: HashSet::new(),
            findings: HashMap::new(),
            allowed: HashSet::new(),
            sessions: HashMap::new(),
        }
    }

    fn err(emit: &mut dyn FnMut(Event), code: ErrorCode, msg: impl Into<String>) {
        emit(Event::Error {
            code,
            message: msg.into(),
        });
    }

    fn executor(&mut self) -> Executor<'_, S> {
        Executor {
            ops: &mut self.ops,
            policy: &self.engine.policy,
            quarantine_dir: self.cfg.data_dir.join("Quarantine"),
            journal_dir: self.cfg.data_dir.join("Journal"),
        }
    }

    fn allow(&mut self, assessments: &[Assessment]) {
        for a in assessments {
            for act in &a.plan {
                self.allowed.insert(key(act));
            }
        }
    }

    pub fn handle(&mut self, req: Request, emit: &mut dyn FnMut(Event)) -> Flow {
        if !self.authed {
            return match req {
                Request::Hello {
                    token,
                    app_version,
                    protocol,
                } => {
                    if !constant_time_eq(&token, &self.cfg.token) {
                        Self::err(emit, ErrorCode::Unauthorized, "令牌无效");
                        return Flow::Stop;
                    }
                    self.authed = true;
                    self.version_ok =
                        protocol == PROTOCOL && app_version == self.cfg.helper_version;
                    if self.version_ok {
                        emit(Event::HelloOk {
                            helper_version: self.cfg.helper_version.clone(),
                            rulepack: self.engine.pack_version().into(),
                        });
                    } else {
                        Self::err(
                            emit,
                            ErrorCode::VersionMismatch,
                            format!(
                                "界面 {app_version} 与助手 {} 版本不一致，请重新安装或升级",
                                self.cfg.helper_version
                            ),
                        );
                    }
                    Flow::Continue
                }
                _ => {
                    Self::err(emit, ErrorCode::Unauthorized, "需要先握手");
                    Flow::Stop
                }
            };
        }
        let mutating = matches!(
            req,
            Request::Suspend { .. }
                | Request::Resume { .. }
                | Request::Execute { .. }
                | Request::Undo { .. }
        );
        if mutating && !self.version_ok {
            Self::err(
                emit,
                ErrorCode::VersionMismatch,
                "版本不一致，已拒绝修改系统的操作",
            );
            return Flow::Continue;
        }
        match req {
            Request::Hello { .. } => Self::err(emit, ErrorCode::BadRequest, "重复握手"),
            Request::BoostPlan => {
                let facts = self.platform.process_facts();
                self.boost = boost::select(&facts, self.engine.whitelist(), &self.engine.policy);
                emit(Event::BoostPlan {
                    selections: self.boost.clone(),
                });
            }
            Request::Suspend { pids } => {
                let (mut ok, mut failed) = (vec![], vec![]);
                for pid in pids {
                    let eligible = self
                        .boost
                        .iter()
                        .any(|s| s.pid == pid && s.decision != Decision::Keep);
                    if !eligible {
                        failed.push((pid, "不在可挂起列表中".into()));
                        continue;
                    }
                    match self.ops.suspend(pid) {
                        Ok(()) => {
                            self.suspended.insert(pid);
                            ok.push(pid);
                        }
                        Err(e) => failed.push((pid, e)),
                    }
                }
                emit(Event::ProcessResult { ok, failed });
            }
            Request::Resume { pids } => {
                let targets: Vec<u32> = if pids.is_empty() {
                    self.suspended.iter().copied().collect()
                } else {
                    pids
                };
                let (mut ok, mut failed) = (vec![], vec![]);
                for pid in targets {
                    if !self.suspended.contains(&pid) {
                        failed.push((pid, "不是墨小净挂起的进程".into()));
                        continue;
                    }
                    match self.ops.resume(pid) {
                        Ok(()) => {
                            self.suspended.remove(&pid);
                            ok.push(pid);
                        }
                        Err(e) => failed.push((pid, e)),
                    }
                }
                emit(Event::ProcessResult { ok, failed });
            }
            Request::Scan => {
                let findings = self.platform.scan(&mut |stage, found| {
                    emit(Event::Progress {
                        stage: stage.into(),
                        found,
                    })
                });
                let assessments = self.engine.assess_all(&findings);
                self.findings = findings.iter().map(|f| (f.id.clone(), f.clone())).collect();
                self.allowed.clear();
                self.allow(&assessments);
                emit(Event::ScanResult {
                    findings,
                    assessments,
                });
            }
            Request::AcceptCloud {
                device_id,
                now_unix,
                results,
            } => {
                let vk = match verifying_key_from_b64(&self.cfg.cloud_pubkey) {
                    Ok(k) => k,
                    Err(e) => {
                        return {
                            Self::err(emit, ErrorCode::Internal, e.to_string());
                            Flow::Continue
                        }
                    }
                };
                let (mut ok, mut rejected) = (vec![], vec![]);
                for r in results {
                    let Some(f) = self.findings.get(&r.body.item_id) else {
                        rejected.push((r.body.item_id.clone(), "本次扫描中没有这一项".into()));
                        continue;
                    };
                    match mowin_proto::accept(&r, f, &device_id, now_unix, &vk, &self.engine.policy)
                    {
                        Ok(a) => ok.push(a),
                        Err(e) => rejected.push((r.body.item_id.clone(), e.to_string())),
                    }
                }
                self.allow(&ok);
                emit(Event::CloudAccepted {
                    assessments: ok,
                    rejected,
                });
            }
            Request::Execute {
                label,
                actions,
                restore_point,
            } => {
                if let Some(bad) = actions.iter().find(|a| !self.allowed.contains(&key(a))) {
                    Self::err(
                        emit,
                        ErrorCode::BadRequest,
                        format!("动作不在本次判定的修复方案中：{}", bad.describe_zh()),
                    );
                    return Flow::Continue;
                }
                let s = self.executor().run(&label, actions, restore_point);
                emit(Event::Session {
                    session: serde_json::to_value(&s).unwrap_or_default(),
                });
                self.sessions.insert(s.id.clone(), s);
            }
            Request::Undo { session_id, index } => {
                let Some(mut s) = self.sessions.remove(&session_id) else {
                    Self::err(emit, ErrorCode::BadRequest, "找不到该修复记录");
                    return Flow::Continue;
                };
                let errors = match index {
                    Some(i) => self
                        .executor()
                        .undo_entry(&mut s, i)
                        .err()
                        .into_iter()
                        .collect(),
                    None => self.executor().undo(&mut s),
                };
                emit(Event::Session {
                    session: serde_json::to_value(&s).unwrap_or_default(),
                });
                if !errors.is_empty() {
                    Self::err(emit, ErrorCode::Internal, errors.join("；"));
                }
                self.sessions.insert(session_id, s);
            }
            Request::ListSessions => {
                let mut sessions: Vec<SessionSummary> = self
                    .sessions
                    .values()
                    .map(|s| SessionSummary {
                        id: s.id.clone(),
                        label: s.label.clone(),
                        created_at: s.created_at.clone(),
                        done: s.count(|x| *x == EntryStatus::Done),
                        failed: s.count(|x| matches!(x, EntryStatus::Failed { .. })),
                        undone: s.count(|x| *x == EntryStatus::Undone),
                    })
                    .collect();
                sessions.sort_by(|a, b| b.created_at.cmp(&a.created_at));
                emit(Event::Sessions { sessions });
            }
            Request::Shutdown => {
                emit(Event::Bye);
                return Flow::Stop;
            }
        }
        Flow::Continue
    }

    /// 载入历史会话（撤销日志目录中的 JSON）。
    pub fn load_sessions(&mut self, sessions: impl IntoIterator<Item = Session>) {
        for s in sessions {
            self.sessions.insert(s.id.clone(), s);
        }
    }
}

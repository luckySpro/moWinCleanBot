//! 界面（普通权限）↔ 提权助手 之间的本地协议：命名管道上的长度前缀 JSON。
//!
//! 帧格式：4 字节小端长度 + UTF-8 JSON。单帧上限 [`MAX_FRAME`]。

use mowin_core::boost::Selection;
use mowin_core::engine::Assessment;
use mowin_core::model::Finding;
use mowin_core::Action;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

pub const MAX_FRAME: usize = 32 * 1024 * 1024;
pub const PROTOCOL: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "req", rename_all = "snake_case")]
pub enum Request {
    /// 第一条消息：携带启动时下发的一次性令牌，版本不一致时助手拒绝危险操作。
    Hello {
        token: String,
        app_version: String,
        protocol: u32,
    },
    /// 列出急救提速的候选进程。
    BoostPlan,
    Suspend {
        pids: Vec<u32>,
    },
    Resume {
        pids: Vec<u32>,
    },
    /// 全量扫描；过程中助手推送 [`Event::Progress`]。
    Scan,
    /// 执行用户确认后的动作。
    Execute {
        label: String,
        actions: Vec<Action>,
        restore_point: bool,
    },
    /// 把云端返回的签名处理方法交给助手；助手自行验签后，这些动作才允许执行。
    AcceptCloud {
        device_id: String,
        now_unix: u64,
        results: Vec<crate::SignedResult>,
    },
    /// 撤销会话；`index` 为空时撤销整个会话。
    Undo {
        session_id: String,
        index: Option<usize>,
    },
    ListSessions,
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: String,
    pub label: String,
    pub created_at: String,
    pub done: usize,
    pub failed: usize,
    pub undone: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    HelloOk {
        helper_version: String,
        rulepack: String,
    },
    Progress {
        stage: String,
        found: usize,
    },
    BoostPlan {
        selections: Vec<Selection>,
    },
    ProcessResult {
        ok: Vec<u32>,
        failed: Vec<(u32, String)>,
    },
    ScanResult {
        findings: Vec<Finding>,
        assessments: Vec<Assessment>,
    },
    /// 云端结果验签后的判定；`rejected` 为验签失败的 item_id 与原因。
    CloudAccepted {
        assessments: Vec<Assessment>,
        rejected: Vec<(String, String)>,
    },
    /// 修复/撤销后的会话（JSON 原样，结构见 mowin-remedy::journal::Session）。
    /// 每个请求只回一个结束事件，撤销中的失败放在 `errors` 里，不能另发 Error，否则后续应答会错位。
    Session {
        session: serde_json::Value,
        #[serde(default)]
        errors: Vec<String>,
    },
    Sessions {
        sessions: Vec<SessionSummary>,
    },
    Error {
        code: ErrorCode,
        message: String,
    },
    Bye,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Unauthorized,
    VersionMismatch,
    BadRequest,
    Busy,
    Internal,
}

#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("帧过大：{0} 字节")]
    TooLarge(usize),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub fn write_frame<W: Write, T: Serialize>(w: &mut W, msg: &T) -> Result<(), FrameError> {
    let body = serde_json::to_vec(msg)?;
    if body.len() > MAX_FRAME {
        return Err(FrameError::TooLarge(body.len()));
    }
    w.write_all(&(body.len() as u32).to_le_bytes())?;
    w.write_all(&body)?;
    w.flush()?;
    Ok(())
}

pub fn read_frame<R: Read, T: for<'de> Deserialize<'de>>(r: &mut R) -> Result<T, FrameError> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    if n > MAX_FRAME {
        return Err(FrameError::TooLarge(n));
    }
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf)?;
    Ok(serde_json::from_slice(&buf)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_limits() {
        let mut buf = vec![];
        write_frame(&mut buf, &Request::Suspend { pids: vec![1, 2] }).unwrap();
        write_frame(&mut buf, &Request::Shutdown).unwrap();
        let mut r = &buf[..];
        assert_eq!(
            read_frame::<_, Request>(&mut r).unwrap(),
            Request::Suspend { pids: vec![1, 2] }
        );
        assert_eq!(read_frame::<_, Request>(&mut r).unwrap(), Request::Shutdown);

        let huge = (MAX_FRAME as u32 + 1).to_le_bytes();
        assert!(matches!(
            read_frame::<_, Request>(&mut &huge[..]),
            Err(FrameError::TooLarge(_))
        ));
        let mut bad = 3u32.to_le_bytes().to_vec();
        bad.extend_from_slice(b"{x}");
        assert!(matches!(
            read_frame::<_, Request>(&mut &bad[..]),
            Err(FrameError::Json(_))
        ));
    }
}

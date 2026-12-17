//! 撤销日志：每次修复一个会话，逐条记录动作、结果和撤销所需的数据。

use crate::RegBackup;
use mowin_core::Action;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Undo {
    Resume {
        pid: u32,
    },
    Suspend {
        pid: u32,
    },
    Irreversible {
        note: String,
    },
    Registry {
        backups: Vec<RegBackup>,
    },
    EnableTask {
        path: String,
    },
    RecreateTask {
        path: String,
        xml: Vec<u8>,
    },
    ServiceStart {
        name: String,
        start: u32,
    },
    Unquarantine {
        original: String,
        stored: String,
        sha256: String,
    },
    FileContent {
        path: String,
        bytes: Vec<u8>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum EntryStatus {
    Done,
    Failed { reason: String },
    Skipped { reason: String },
    Undone,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub action: Action,
    #[serde(flatten)]
    pub status: EntryStatus,
    pub undo: Option<Undo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub label: String,
    pub created_at: String,
    /// None：未请求；Some(true)：已创建；Some(false)：创建失败。
    pub restore_point: Option<bool>,
    pub notes: Vec<String>,
    pub entries: Vec<Entry>,
}

impl Session {
    pub fn new(label: &str) -> Self {
        let now = time::OffsetDateTime::now_utc();
        Session {
            id: format!(
                "{}-{}",
                now.unix_timestamp(),
                &uuid::Uuid::new_v4().to_string()[..8]
            ),
            label: label.into(),
            created_at: now
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default(),
            restore_point: None,
            notes: vec![],
            entries: vec![],
        }
    }

    pub fn count(&self, f: impl Fn(&EntryStatus) -> bool) -> usize {
        self.entries.iter().filter(|e| f(&e.status)).count()
    }
}

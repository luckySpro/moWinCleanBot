//! 文件整理：把「重复」拆成三种风险不同的情况分别处理。
//!
//! | 类型 | 怎么认定 | 默认动作 |
//! | --- | --- | --- |
//! | [`Kind::Same`] | 大小 → 首中尾抽样 → 全文 SHA-256，移走前再逐字节比对 | 勾选明显多余的副本 |
//! | [`Kind::Version`] | 去掉「副本 / v2 / 最终版 / 日期」后同名，再比较正文相似度 | 不勾选，只标出最新 |
//! | [`Kind::Name`] | 文件名完全一样但内容不同 | 不勾选，仅提示 |
//!
//! 任何操作都只是同盘改名（移到暂存区或归档文件夹），可以撤销；只有用户点「释放空间」才真正删除。

pub mod hold;
pub mod names;
pub mod scan;
pub mod similar;
pub mod walk;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Same,
    Version,
    Name,
}

/// 文件所在位置的性质，决定保留哪一份、要不要默认勾选。数值越小越值得保留。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// 用户自己归类的文件夹
    Folder,
    Desktop,
    Download,
    /// 微信 / QQ / 钉钉等收到的文件：移走后聊天记录里会打不开，所以从不默认勾选
    Chat,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileItem {
    pub path: String,
    pub name: String,
    pub dir: String,
    pub size: u64,
    /// 修改时间，Unix 毫秒
    pub modified: i64,
    pub origin: Origin,
    /// 文件名带「副本」「(1)」之类的复制痕迹
    pub copy: bool,
    /// 文件名里的版本标记原文，如「v2」「最终版」
    pub marks: Vec<String>,
    /// 与最新一份正文的相似度 0–1；无法比较时为空
    pub similarity: Option<f32>,
    /// 默认是否勾选（只有内容完全相同的多余副本才会为真）
    pub suggested: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hint {
    /// 只有日期不同，更像日报、月报这类不同期的文件
    Series,
    /// 版本号或「最终版」标记不在最近修改的那份上
    OrderMismatch,
    /// 正文差别很大，可能不是同一份文件
    LowSimilarity,
    /// 这类文件无法读取正文，只按文件名判断
    NameOnly,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    /// 第一份是建议保留的（相同内容：位置最合适；多版本：最近修改）
    pub files: Vec<FileItem>,
    pub hints: Vec<Hint>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub groups: Vec<Group>,
    pub files: u64,
    /// 仅在云端、没有下载到本机的文件（跳过，避免触发下载）
    pub cloud_only: u64,
    /// 没有权限或正被占用、读不了的文件和文件夹
    pub unreadable: u64,
    pub cancelled: bool,
    pub ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Walk,
    Hash,
    Compare,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    pub stage: Stage,
    pub files: u64,
    pub percent: u32,
}

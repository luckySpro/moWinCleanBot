//! 墨小净领域核心。
//!
//! 这里只有纯规则，不依赖 Windows API，可以在任何平台上测试：
//! - [`model`]：扫描得到的发现项与判定结果
//! - [`action`]：修复动作 DSL（AI 与规则都只能使用这些动作）
//! - [`normalize`]：路径与命令行脱敏、规范化
//! - [`rules`] / [`engine`]：规则匹配与判定
//! - [`safety`]：不可触碰名单与动作安全校验
//! - [`rulepack`]：ed25519 签名规则包

pub mod action;
pub mod boost;
pub mod engine;
mod glob;
pub mod model;
pub mod normalize;
pub mod rulepack;
pub mod rules;
pub mod safety;

pub use action::{Action, Plan};
pub use engine::{Assessment, Engine};
pub use model::{Finding, ItemKind, Verdict};
pub use rulepack::{RulePack, SignedRulePack};
pub use safety::{SafetyPolicy, SafetyViolation};

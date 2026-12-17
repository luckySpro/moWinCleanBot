//! 服务端 HTTP 接口的其余数据结构（设备注册、额度、规则包、应用建议）。
//!
//! 所有接口以 `/v1` 为前缀，除 `POST /v1/devices` 外都需要 `Authorization: Bearer <设备令牌>`。
//!
//! | 方法 | 路径 | 请求 | 响应 |
//! | --- | --- | --- | --- |
//! | POST | `/v1/devices` | [`RegisterRequest`] | [`RegisterResponse`] |
//! | GET | `/v1/rulepack?current=<版本>` | — | `200` [`mowin_core::rulepack::SignedRulePack`] / `204` 已是最新 |
//! | POST | `/v1/lookup` | [`crate::ItemsRequest`] | [`crate::LookupResponse`] |
//! | POST | `/v1/analyze` | [`crate::ItemsRequest`] | `202` [`crate::AnalyzeAccepted`] / `402` [`ApiError`]（额度不足） |
//! | GET | `/v1/jobs/{id}` | — | [`crate::JobStatus`] |
//! | POST | `/v1/jobs/{id}/evidence` | [`crate::EvidenceSubmission`] | `204` |
//! | POST | `/v1/feedback` | [`crate::Feedback`] | `204` |
//! | GET | `/v1/quota` | — | [`QuotaStatus`] |
//! | GET | `/v1/advice` | — | [`SignedAdvice`]（应用处置建议，如 360 类软件的卸载建议） |
//! | GET | `/v1/notices` | — | [`Notices`]（被下线的规则/判定，提示用户撤销） |
//! | GET | `/v1/plans` | — | [`Vec<PricePlan>`] |
//! | POST | `/v1/orders` | [`CreateOrder`] | [`OrderCreated`] |
//! | GET | `/v1/orders/{id}` | — | [`OrderStatus`] |
//! | POST | `/v1/redeem` | [`Redeem`] | [`QuotaStatus`] |
//! | POST | `/v1/account/bind` | [`AccountBind`] | [`QuotaStatus`]（额度合并到账号） |
//! | POST | `/v1/account/unbind` | — | [`QuotaStatus`] |

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegisterRequest {
    pub version: String,
    pub os: String,
    #[serde(default)]
    pub rulepack: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegisterResponse {
    pub device_id: String,
    /// 设备令牌，只返回这一次；服务端只存哈希。
    pub token: String,
    /// 服务端签名公钥（base64），与客户端内置公钥一致时才信任。
    pub pubkey: String,
}

/// 错误响应体。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApiError {
    /// `unauthorized`、`quota_exhausted`、`rate_limited`、`bad_request`、`not_found`、`banned`、`internal`。
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuotaStatus {
    /// 剩余免费体验次数。
    pub trial_left: u32,
    /// 剩余点数（1 点 = 1 个指纹的 AI 分析）。
    pub credits: u32,
    /// 订阅到期时间（Unix 秒），无订阅为 `None`。
    pub subscription_until: Option<u64>,
    /// 订阅用户当日已用 / 公平使用上限。
    pub fair_use_today: u32,
    pub fair_use_limit: u32,
}

impl QuotaStatus {
    pub fn subscribed(&self, now: u64) -> bool {
        self.subscription_until.is_some_and(|t| t > now)
    }
}

/// 一个应用的处置建议（管理后台「应用档案」维护）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppAdvice {
    pub id: String,
    pub name: String,
    /// `rogue_security`（流氓安全软件）、`pup`、`adware`、`bloatware`、`optional_system`（可关闭的系统组件）、`other`。
    pub category: String,
    /// 匹配：签名者（精确，不区分大小写）。
    #[serde(default)]
    pub signers: Vec<String>,
    /// 匹配：进程映像名或服务名（小写）。
    #[serde(default)]
    pub images: Vec<String>,
    #[serde(default)]
    pub services: Vec<String>,
    /// 给用户看的说明。
    pub advice_zh: String,
    /// 卸载建议（步骤或注意事项）。
    #[serde(default)]
    pub uninstall_zh: String,
    /// `uninstall`（建议卸载）、`disable`（建议关闭）、`keep`（保留）、`info`（仅提示）。
    pub recommendation: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdviceList {
    pub version: u64,
    pub apps: Vec<AppAdvice>,
}

/// 签名的应用建议列表，格式与规则包相同：`payload` 为 JSON 原文。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignedAdvice {
    pub key_id: String,
    pub payload: String,
    pub signature: String,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum BlobError {
    #[error("签名无效")]
    BadSignature,
    #[error("内容无效：{0}")]
    Malformed(String),
}

impl AdviceList {
    pub fn sign(&self, key: &SigningKey, key_id: &str) -> SignedAdvice {
        let payload = serde_json::to_string(self).expect("AdviceList 总能序列化");
        SignedAdvice {
            key_id: key_id.into(),
            signature: B64.encode(key.sign(payload.as_bytes()).to_bytes()),
            payload,
        }
    }
}

impl SignedAdvice {
    pub fn verify(&self, key: &VerifyingKey) -> Result<AdviceList, BlobError> {
        let raw = B64
            .decode(&self.signature)
            .map_err(|e| BlobError::Malformed(e.to_string()))?;
        let sig = Signature::from_slice(&raw).map_err(|e| BlobError::Malformed(e.to_string()))?;
        key.verify(self.payload.as_bytes(), &sig)
            .map_err(|_| BlobError::BadSignature)?;
        serde_json::from_str(&self.payload).map_err(|e| BlobError::Malformed(e.to_string()))
    }
}

/// 被下线的判定：执行过的客户端应提示「建议撤销」（PLAN §5.2.6）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notices {
    pub retired: Vec<RetiredSource>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetiredSource {
    /// 与 [`crate::FeedbackEntry::source`] 相同的来源标识，如 `rule:R-ST-0001`、`cache:C-…`。
    /// 知识库判定按指纹下线：同一指纹的每个非规则来源各列一条，`fingerprint` 有值。
    pub source: String,
    pub fingerprint: Option<String>,
    pub reason_zh: String,
    pub retired_at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PricePlan {
    pub id: String,
    pub name_zh: String,
    /// `credits` 或 `subscription`。
    pub kind: String,
    /// 点数或订阅天数。
    pub amount: u32,
    /// 人民币分。
    pub price_cny_fen: u32,
    /// 美分（Stripe）。
    pub price_usd_cents: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateOrder {
    pub plan_id: String,
    /// `wechat`、`alipay`、`stripe`。
    pub channel: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrderCreated {
    pub order_id: String,
    /// 微信/支付宝：二维码内容；Stripe：支付页 URL。
    pub pay_url: String,
    pub expires_at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrderStatus {
    pub order_id: String,
    /// `pending`、`paid`、`expired`、`refunded`。
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Redeem {
    pub code: String,
}

/// 绑定账号：`create` 为真时注册新账号，否则登录已有账号。绑定后点数与订阅归账号，多台设备共享。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountBind {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub create: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advice_sign_verify() {
        let key = SigningKey::generate(&mut rand::rngs::OsRng);
        let list = AdviceList {
            version: 3,
            apps: vec![AppAdvice {
                id: "360sd".into(),
                name: "360 杀毒".into(),
                category: "rogue_security".into(),
                signers: vec!["Beijing Qihu Technology Co., Ltd.".into()],
                images: vec!["360sd.exe".into()],
                services: vec![],
                advice_zh: "捆绑推广多".into(),
                uninstall_zh: "从设置-应用卸载".into(),
                recommendation: "uninstall".into(),
            }],
        };
        let s = list.sign(&key, "k");
        assert_eq!(s.verify(&key.verifying_key()).unwrap(), list);
        let mut t = s.clone();
        t.payload = t.payload.replace("360", "361");
        assert_eq!(t.verify(&key.verifying_key()), Err(BlobError::BadSignature));
    }
}

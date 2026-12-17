//! 签名规则包。服务端每天发布一次；客户端只接受签名有效且版本不低于当前的包。

use crate::rules::{CompiledRule, Rule, RuleError};
use crate::safety::ProtectedAdditions;
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};

pub const FORMAT: u32 = 1;

/// 白名单：命中即判正常，不再匹配规则。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Whitelist {
    /// 可信签名者（精确匹配，不区分大小写）。
    pub signers: Vec<String>,
    pub sha256: Vec<String>,
}

impl Whitelist {
    pub fn trusts_signer(&self, signer: &str) -> bool {
        self.signers.iter().any(|s| s.eq_ignore_ascii_case(signer))
    }
    pub fn trusts_hash(&self, h: &str) -> bool {
        self.sha256.iter().any(|s| s.eq_ignore_ascii_case(h))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RulePack {
    pub format: u32,
    /// 形如 `2026.12.17-1`。
    pub version: String,
    pub created_at: String,
    #[serde(default)]
    pub whitelist: Whitelist,
    #[serde(default)]
    pub protected: ProtectedAdditions,
    #[serde(default)]
    pub rules: Vec<Rule>,
}

/// 网络/磁盘上的签名包：`payload` 是规则包 JSON 原文，`signature` 是对其字节的 ed25519 签名（base64）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignedRulePack {
    pub key_id: String,
    pub payload: String,
    pub signature: String,
}

#[derive(Debug, thiserror::Error)]
pub enum PackError {
    #[error("签名无效")]
    BadSignature,
    #[error("签名格式错误：{0}")]
    Malformed(String),
    #[error("规则包格式 {0} 不受支持")]
    UnsupportedFormat(u32),
    #[error("规则包版本 {new} 不高于当前 {current}，拒绝回滚")]
    Rollback { new: String, current: String },
    #[error("规则包 JSON 无效：{0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Rule(#[from] RuleError),
}

impl RulePack {
    pub fn sign(&self, key: &SigningKey, key_id: &str) -> Result<SignedRulePack, PackError> {
        let payload = serde_json::to_string(self)?;
        let sig = key.sign(payload.as_bytes());
        Ok(SignedRulePack {
            key_id: key_id.into(),
            payload,
            signature: B64.encode(sig.to_bytes()),
        })
    }

    /// 预编译全部规则；有任何一条无效就整包拒绝。
    pub fn compile(&self) -> Result<Vec<CompiledRule>, PackError> {
        Ok(self
            .rules
            .iter()
            .cloned()
            .map(CompiledRule::compile)
            .collect::<Result<_, _>>()?)
    }
}

impl SignedRulePack {
    /// 验签并解析。`current_version` 为当前已安装版本，新包必须严格更新（首次安装传 `None`）。
    pub fn verify(
        &self,
        key: &VerifyingKey,
        current_version: Option<&str>,
    ) -> Result<RulePack, PackError> {
        let raw = B64
            .decode(&self.signature)
            .map_err(|e| PackError::Malformed(e.to_string()))?;
        let sig = Signature::from_slice(&raw).map_err(|e| PackError::Malformed(e.to_string()))?;
        key.verify(self.payload.as_bytes(), &sig)
            .map_err(|_| PackError::BadSignature)?;
        let pack: RulePack = serde_json::from_str(&self.payload)?;
        if pack.format != FORMAT {
            return Err(PackError::UnsupportedFormat(pack.format));
        }
        if let Some(cur) = current_version {
            if version_key(&pack.version) <= version_key(cur) {
                return Err(PackError::Rollback {
                    new: pack.version,
                    current: cur.into(),
                });
            }
        }
        pack.compile()?;
        Ok(pack)
    }
}

/// `2026.12.17-3` → [2026, 12, 17, 3]，无法解析的部分视为 0。
pub fn version_key(v: &str) -> Vec<u64> {
    v.split(['.', '-'])
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

/// 解析 base64 公钥（32 字节）。
pub fn verifying_key_from_b64(s: &str) -> Result<VerifyingKey, PackError> {
    let raw = B64
        .decode(s.trim())
        .map_err(|e| PackError::Malformed(e.to_string()))?;
    let arr: [u8; 32] = raw
        .try_into()
        .map_err(|_| PackError::Malformed("公钥长度不是 32 字节".into()))?;
    VerifyingKey::from_bytes(&arr).map_err(|e| PackError::Malformed(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(v: &str) -> RulePack {
        RulePack {
            format: FORMAT,
            version: v.into(),
            created_at: "2026-12-17T00:00:00Z".into(),
            whitelist: Whitelist::default(),
            protected: Default::default(),
            rules: vec![],
        }
    }

    #[test]
    fn sign_verify_roundtrip_and_tamper() {
        let key = SigningKey::generate(&mut rand::rngs::OsRng);
        let signed = pack("2026.12.17-1").sign(&key, "k1").unwrap();
        assert_eq!(
            signed.verify(&key.verifying_key(), None).unwrap().version,
            "2026.12.17-1"
        );

        let mut tampered = signed.clone();
        tampered.payload = tampered.payload.replace("2026.12.17-1", "2026.12.17-9");
        assert!(matches!(
            tampered.verify(&key.verifying_key(), None),
            Err(PackError::BadSignature)
        ));

        let other = SigningKey::generate(&mut rand::rngs::OsRng);
        assert!(matches!(
            signed.verify(&other.verifying_key(), None),
            Err(PackError::BadSignature)
        ));
    }

    #[test]
    fn rollback_is_rejected() {
        let key = SigningKey::generate(&mut rand::rngs::OsRng);
        let signed = pack("2026.12.9-1").sign(&key, "k1").unwrap();
        assert!(matches!(
            signed.verify(&key.verifying_key(), Some("2026.12.17-1")),
            Err(PackError::Rollback { .. })
        ));
        assert!(matches!(
            signed.verify(&key.verifying_key(), Some("2026.12.9-1")),
            Err(PackError::Rollback { .. })
        ));
        assert!(signed
            .verify(&key.verifying_key(), Some("2026.12.8-5"))
            .is_ok());
    }

    #[test]
    fn version_ordering_is_numeric() {
        assert!(version_key("2026.12.10-1") > version_key("2026.12.9-1"));
        assert!(version_key("2026.12.9-10") > version_key("2026.12.9-2"));
    }
}

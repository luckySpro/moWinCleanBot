use crate::ai::Provider;
use crate::config::{Config, Tunables};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use ed25519_dalek::SigningKey;
use mowin_core::rulepack::Whitelist;
use mowin_core::rules::CompiledRule;
use mowin_core::safety::ProtectedAdditions;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

/// 当前规则集合（内存缓存，规则或白名单变化后重建）。
#[derive(Default)]
pub struct RuleSet {
    /// 已发布规则。
    pub published: Vec<CompiledRule>,
    /// 灰度中的规则（只对灰度桶内设备生效）。
    pub gray: Vec<CompiledRule>,
    pub whitelist: Whitelist,
    pub protected: ProtectedAdditions,
}

pub struct Inner {
    pub db: SqlitePool,
    pub config: Config,
    pub key: SigningKey,
    pub ai: Provider,
    pub http: reqwest::Client,
    pub rules: RwLock<Arc<RuleSet>>,
    pub tunables: RwLock<Tunables>,
    /// 唤醒 AI 任务执行器。
    pub job_notify: tokio::sync::Notify,
    /// 设备限流：设备 ID → (分钟编号, 次数)。
    pub rate: Mutex<HashMap<String, (i64, i64)>>,
}

pub type AppState = Arc<Inner>;

/// 开发密钥：与 `mowin-rulepack --dev` 相同，只用于开发与测试。
pub fn dev_key() -> SigningKey {
    let seed: [u8; 32] = Sha256::digest(b"mocleanbot-dev-rulepack-key-INSECURE").into();
    SigningKey::from_bytes(&seed)
}

pub fn signing_key(cfg: &Config) -> anyhow::Result<SigningKey> {
    match &cfg.signing_key_b64 {
        None => Ok(dev_key()),
        Some(b) => {
            let raw = B64.decode(b.trim())?;
            let seed: [u8; 32] = raw
                .try_into()
                .map_err(|_| anyhow::anyhow!("MOWIN_SIGNING_KEY 必须是 32 字节种子的 base64"))?;
            Ok(SigningKey::from_bytes(&seed))
        }
    }
}

impl Inner {
    pub fn pubkey_b64(&self) -> String {
        B64.encode(self.key.verifying_key().to_bytes())
    }
    pub fn rules(&self) -> Arc<RuleSet> {
        self.rules.read().expect("rules lock").clone()
    }
    pub fn tun(&self) -> Tunables {
        self.tunables.read().expect("tunables lock").clone()
    }
    pub fn is_dev_key(&self) -> bool {
        self.config.signing_key_b64.is_none()
    }
}

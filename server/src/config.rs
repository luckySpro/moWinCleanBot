//! 部署配置（环境变量）与可在管理后台调整的运行参数（settings 表）。

use crate::util::now;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

/// 部署配置：只在启动时读取环境变量，含密钥，不进数据库。
#[derive(Debug, Clone, Default)]
pub struct Config {
    pub listen: String,
    pub database_url: String,
    /// 对外地址，用于支付回调与 Stripe 跳转，如 `https://api.example.com`。
    pub public_url: String,
    /// ed25519 私钥种子（base64，32 字节）。`None` 时使用开发密钥。
    pub signing_key_b64: Option<String>,
    pub key_id: String,
    pub ai: AiConfig,
    pub wechat: Option<WechatConfig>,
    pub alipay: Option<AlipayConfig>,
    pub stripe: Option<StripeConfig>,
}

#[derive(Debug, Clone, Default)]
pub struct AiConfig {
    /// `claude`、`openai`、`mock`、`none`。
    pub provider: String,
    pub model: String,
    pub api_key: String,
    /// OpenAI 兼容接口的地址，如 `https://api.deepseek.com/v1`。
    pub base_url: String,
}

#[derive(Debug, Clone)]
pub struct WechatConfig {
    pub mchid: String,
    pub appid: String,
    /// 商户 API 证书序列号。
    pub serial_no: String,
    /// 商户 API 私钥 PEM（PKCS#8）。
    pub private_key_pem: String,
    /// APIv3 密钥（32 字节）。
    pub api_v3_key: String,
    /// 微信支付平台公钥 PEM，用于验证回调签名。
    pub platform_public_key_pem: String,
}

#[derive(Debug, Clone)]
pub struct AlipayConfig {
    pub app_id: String,
    /// 应用私钥 PEM（PKCS#8 或 PKCS#1）。
    pub private_key_pem: String,
    /// 支付宝公钥 PEM。
    pub alipay_public_key_pem: String,
    pub gateway: String,
}

#[derive(Debug, Clone)]
pub struct StripeConfig {
    pub secret_key: String,
    pub webhook_secret: String,
}

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.trim().is_empty())
}

/// 读取密钥：值本身是 PEM 或裸 base64（支付宝开放平台下载的格式），或是指向文件的路径。
fn pem(k: &str) -> Option<String> {
    let v = env(k)?;
    if v.contains("-----BEGIN") {
        return Some(v);
    }
    match std::fs::read_to_string(&v) {
        Ok(s) => Some(s),
        Err(_) => Some(v),
    }
}

impl Config {
    pub fn from_env() -> Self {
        let provider = env("MOWIN_AI_PROVIDER").unwrap_or_else(|| {
            if env("ANTHROPIC_API_KEY").is_some() {
                "claude".into()
            } else if env("MOWIN_OPENAI_KEY").is_some() {
                "openai".into()
            } else {
                "none".into()
            }
        });
        let ai = match provider.as_str() {
            "claude" => AiConfig {
                model: env("MOWIN_AI_MODEL").unwrap_or_else(|| "claude-opus-5-5".into()),
                api_key: env("ANTHROPIC_API_KEY").unwrap_or_default(),
                base_url: env("ANTHROPIC_BASE_URL")
                    .unwrap_or_else(|| "https://api.anthropic.com".into()),
                provider,
            },
            "openai" => AiConfig {
                model: env("MOWIN_AI_MODEL").unwrap_or_else(|| "deepseek-chat".into()),
                api_key: env("MOWIN_OPENAI_KEY").unwrap_or_default(),
                base_url: env("MOWIN_OPENAI_BASE")
                    .unwrap_or_else(|| "https://api.deepseek.com/v1".into()),
                provider,
            },
            _ => AiConfig {
                provider,
                ..Default::default()
            },
        };
        let wechat = (|| {
            Some(WechatConfig {
                mchid: env("WECHAT_MCHID")?,
                appid: env("WECHAT_APPID")?,
                serial_no: env("WECHAT_SERIAL_NO")?,
                private_key_pem: pem("WECHAT_PRIVATE_KEY")?,
                api_v3_key: env("WECHAT_APIV3_KEY")?,
                platform_public_key_pem: pem("WECHAT_PLATFORM_PUBLIC_KEY")?,
            })
        })();
        let alipay = (|| {
            Some(AlipayConfig {
                app_id: env("ALIPAY_APP_ID")?,
                private_key_pem: pem("ALIPAY_PRIVATE_KEY")?,
                alipay_public_key_pem: pem("ALIPAY_PUBLIC_KEY")?,
                gateway: env("ALIPAY_GATEWAY")
                    .unwrap_or_else(|| "https://openapi.alipay.com/gateway.do".into()),
            })
        })();
        let stripe = (|| {
            Some(StripeConfig {
                secret_key: env("STRIPE_SECRET_KEY")?,
                webhook_secret: env("STRIPE_WEBHOOK_SECRET")?,
            })
        })();
        Config {
            listen: env("MOWIN_LISTEN").unwrap_or_else(|| "0.0.0.0:8080".into()),
            database_url: env("MOWIN_DATABASE_URL")
                .unwrap_or_else(|| "sqlite://data/mowin.db?mode=rwc".into()),
            public_url: env("MOWIN_PUBLIC_URL").unwrap_or_else(|| "http://localhost:8080".into()),
            signing_key_b64: env("MOWIN_SIGNING_KEY"),
            key_id: env("MOWIN_KEY_ID").unwrap_or_else(|| "k1".into()),
            ai,
            wechat,
            alipay,
            stripe,
        }
    }
}

/// 运行参数：管理后台「设置」页可改，保存在 settings 表，缺省取默认值。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tunables {
    /// 新设备免费 AI 分析次数。
    pub trial_free: i64,
    /// 灰度规则包覆盖的设备比例（0–100）。
    pub gray_percent: i64,
    /// 灰度规则多少小时无撤销信号后转全量。
    pub gray_promote_hours: i64,
    /// AI 判定缓存天数。
    pub cache_days: i64,
    /// 同一指纹多少天内复查免费。
    pub free_recheck_days: i64,
    /// 订阅用户每日公平使用上限（指纹数）。
    pub fair_use_daily: i64,
    /// 临时规则：至少多少台不同设备执行成功。
    pub provisional_min_devices: i64,
    /// 临时规则：执行后多少小时内无撤销。
    pub provisional_quiet_hours: i64,
    /// 候选正式规则：至少多少台不同设备。
    pub formal_min_devices: i64,
    /// 撤销率超过此值自动下线。
    pub retire_undo_rate: f64,
    /// 计算撤销率的最少样本。
    pub retire_min_samples: i64,
    /// 每台设备每分钟最多请求数。
    pub device_rate_per_min: i64,
    /// 单次 AI 分析超时秒数。
    pub ai_timeout_secs: i64,
    /// 每日流水线运行的 UTC 小时。
    pub daily_hour_utc: i64,
}

impl Default for Tunables {
    fn default() -> Self {
        Tunables {
            trial_free: 3,
            gray_percent: 5,
            gray_promote_hours: 24,
            cache_days: 7,
            free_recheck_days: 30,
            fair_use_daily: 200,
            provisional_min_devices: 3,
            provisional_quiet_hours: 48,
            formal_min_devices: 20,
            retire_undo_rate: 0.05,
            retire_min_samples: 10,
            device_rate_per_min: 120,
            ai_timeout_secs: 60,
            daily_hour_utc: 16, // 北京时间 0 点
        }
    }
}

impl Tunables {
    pub fn validate(&self) -> Result<(), String> {
        let pos = [
            ("trial_free", self.trial_free, 0),
            ("gray_promote_hours", self.gray_promote_hours, 1),
            ("cache_days", self.cache_days, 1),
            ("free_recheck_days", self.free_recheck_days, 0),
            ("fair_use_daily", self.fair_use_daily, 1),
            ("provisional_min_devices", self.provisional_min_devices, 1),
            ("provisional_quiet_hours", self.provisional_quiet_hours, 0),
            ("formal_min_devices", self.formal_min_devices, 1),
            ("retire_min_samples", self.retire_min_samples, 1),
            ("device_rate_per_min", self.device_rate_per_min, 1),
            ("ai_timeout_secs", self.ai_timeout_secs, 5),
        ];
        for (k, v, min) in pos {
            if v < min {
                return Err(format!("{k} 不能小于 {min}"));
            }
        }
        if !(0..=100).contains(&self.gray_percent) {
            return Err("gray_percent 必须在 0–100 之间".into());
        }
        if !(0..=23).contains(&self.daily_hour_utc) {
            return Err("daily_hour_utc 必须在 0–23 之间".into());
        }
        if !(0.0..=1.0).contains(&self.retire_undo_rate) {
            return Err("retire_undo_rate 必须在 0–1 之间".into());
        }
        if self.formal_min_devices < self.provisional_min_devices {
            return Err("正式规则的设备数门槛不能低于临时规则".into());
        }
        Ok(())
    }

    pub async fn load(db: &SqlitePool) -> sqlx::Result<Self> {
        let v: Option<String> =
            sqlx::query_scalar("SELECT value FROM settings WHERE key = 'tunables'")
                .fetch_optional(db)
                .await?;
        Ok(v.and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default())
    }

    pub async fn save(&self, db: &SqlitePool) -> sqlx::Result<()> {
        let _ = now();
        sqlx::query("INSERT INTO settings(key, value) VALUES ('tunables', ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
            .bind(serde_json::to_string(self).unwrap_or_default())
            .execute(db)
            .await?;
        Ok(())
    }
}

//! 强制升级策略（PLAN / 技能附录 E）：发行版附带 `policy.json` 与 minisign 签名 `policy.json.sig`，
//! 用与 Tauri updater 相同的公钥验签后才采信。网络失败本身绝不触发强制；缓存只升不降。

use base64::Engine as _;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    pub version: String,
    pub minimum: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub pub_date: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Status {
    Unknown {
        reason: String,
    },
    UpToDate {
        current: String,
    },
    Optional {
        current: String,
        latest: String,
        notes: String,
        /// true：只能去下载页手动更新（没有签名升级通道）。
        #[serde(default)]
        manual: bool,
    },
    Required {
        current: String,
        latest: String,
        minimum: String,
        notes: String,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum PolicyError {
    #[error("未配置升级签名公钥")]
    NoKey,
    #[error("公钥格式错误")]
    BadKey,
    #[error("签名格式错误")]
    BadSig,
    #[error("签名校验失败")]
    Verify,
    #[error("策略格式错误：{0}")]
    Format(String),
}

fn decode_b64_text(s: &str) -> Option<String> {
    let b = base64::engine::general_purpose::STANDARD
        .decode(s.trim())
        .ok()?;
    String::from_utf8(b).ok()
}

/// `pubkey_b64` / `sig_b64` 与 Tauri updater 一致：minisign 文本整体再做 base64。
pub fn verify(policy: &[u8], sig_b64: &str, pubkey_b64: &str) -> Result<Policy, PolicyError> {
    if pubkey_b64.trim().is_empty() {
        return Err(PolicyError::NoKey);
    }
    let pk_text = decode_b64_text(pubkey_b64).ok_or(PolicyError::BadKey)?;
    let pk = minisign_verify::PublicKey::decode(&pk_text).map_err(|_| PolicyError::BadKey)?;
    let sig_text = decode_b64_text(sig_b64).ok_or(PolicyError::BadSig)?;
    let sig = minisign_verify::Signature::decode(&sig_text).map_err(|_| PolicyError::BadSig)?;
    pk.verify(policy, &sig, false)
        .map_err(|_| PolicyError::Verify)?;
    let p: Policy =
        serde_json::from_slice(policy).map_err(|e| PolicyError::Format(e.to_string()))?;
    let (v, m) = (parse(&p.version)?, parse(&p.minimum)?);
    if m > v {
        return Err(PolicyError::Format("minimum 高于 version".into()));
    }
    Ok(p)
}

fn parse(s: &str) -> Result<semver::Version, PolicyError> {
    semver::Version::parse(s.trim_start_matches('v'))
        .map_err(|e| PolicyError::Format(format!("{s}: {e}")))
}

/// 合并缓存：version 与 minimum 各取较大者，旧镜像或离线不能降低最低版本。
pub fn merge(cached: Option<Policy>, fresh: Policy) -> Policy {
    let Some(c) = cached else { return fresh };
    let max = |a: &str, b: &str| match (parse(a), parse(b)) {
        (Ok(x), Ok(y)) if x >= y => a.to_string(),
        (Ok(_), Ok(_)) => b.to_string(),
        (Err(_), _) => b.to_string(),
        (_, Err(_)) => a.to_string(),
    };
    let newer = parse(&fresh.version).ok() >= parse(&c.version).ok();
    Policy {
        version: max(&c.version, &fresh.version),
        minimum: max(&c.minimum, &fresh.minimum),
        notes: if newer { fresh.notes } else { c.notes },
        pub_date: if newer { fresh.pub_date } else { c.pub_date },
    }
}

pub fn decide(current: &str, p: &Policy) -> Status {
    let (Ok(cur), Ok(ver), Ok(min)) = (parse(current), parse(&p.version), parse(&p.minimum)) else {
        return Status::Unknown {
            reason: "版本号无法解析".into(),
        };
    };
    if cur < min {
        Status::Required {
            current: current.into(),
            latest: p.version.clone(),
            minimum: p.minimum.clone(),
            notes: p.notes.clone(),
        }
    } else if cur < ver {
        Status::Optional {
            current: current.into(),
            latest: p.version.clone(),
            notes: p.notes.clone(),
            manual: false,
        }
    } else {
        Status::UpToDate {
            current: current.into(),
        }
    }
}

/// 没有签名策略时的退路：看 GitHub Releases 列表里最新的、带 Windows 客户端的版本。
/// 这份列表没有签名，所以只用来提示，绝不会变成强制升级。
pub fn from_releases(current: &str, json: &[u8]) -> Status {
    let unknown = |r: &str| Status::Unknown { reason: r.into() };
    let Ok(list) = serde_json::from_slice::<Vec<serde_json::Value>>(json) else {
        return unknown("版本列表格式错误");
    };
    let Ok(cur) = parse(current) else {
        return unknown("版本号无法解析");
    };
    let newest = list
        .iter()
        .filter(|r| r["draft"].as_bool() != Some(true))
        .filter(|r| {
            r["assets"].as_array().is_some_and(|a| {
                a.iter()
                    .any(|x| x["name"].as_str().is_some_and(|n| n.ends_with(".exe")))
            })
        })
        .filter_map(|r| Some((parse(r["tag_name"].as_str()?).ok()?, r)))
        .max_by(|a, b| a.0.cmp(&b.0));
    match newest {
        Some((v, r)) if v > cur => Status::Optional {
            current: current.into(),
            latest: v.to_string(),
            notes: r["body"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(600)
                .collect(),
            manual: true,
        },
        Some(_) => Status::UpToDate {
            current: current.into(),
        },
        None => unknown("没有找到已发布的版本"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn releases_only_hint_and_need_a_client_exe() {
        let json = br#"[
            {"tag_name":"v0.4.0","draft":false,"assets":[{"name":"server_linux-x64"}]},
            {"tag_name":"v0.3.0","draft":false,"prerelease":true,"body":"n","assets":[{"name":"moCleanBot_0.3.0_x64.exe"}]},
            {"tag_name":"v0.9.0","draft":true,"assets":[{"name":"a.exe"}]}
        ]"#;
        assert!(
            matches!(from_releases("0.2.0", json), Status::Optional { latest, manual: true, .. } if latest == "0.3.0")
        );
        assert!(matches!(
            from_releases("0.3.0", json),
            Status::UpToDate { .. }
        ));
        assert!(matches!(
            from_releases("0.2.0", b"{}"),
            Status::Unknown { .. }
        ));
    }

    fn keypair() -> (String, minisign::SecretKey) {
        let kp = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let pk = kp.pk.to_box().unwrap().to_string();
        (base64::engine::general_purpose::STANDARD.encode(pk), kp.sk)
    }
    fn sign(sk: &minisign::SecretKey, data: &[u8]) -> String {
        let sb = minisign::sign(None, sk, Cursor::new(data), None, None).unwrap();
        base64::engine::general_purpose::STANDARD.encode(sb.to_string())
    }
    fn pol(v: &str, m: &str) -> Policy {
        Policy {
            version: v.into(),
            minimum: m.into(),
            notes: String::new(),
            pub_date: String::new(),
        }
    }

    #[test]
    fn semver_not_string_compare() {
        assert_eq!(
            decide("0.9.0", &pol("0.10.0", "0.1.0")),
            Status::Optional {
                current: "0.9.0".into(),
                latest: "0.10.0".into(),
                notes: String::new(),
                manual: false,
            }
        );
        assert!(matches!(
            decide("0.9.0", &pol("0.10.0", "0.10.0")),
            Status::Required { .. }
        ));
        assert!(matches!(
            decide("0.10.0", &pol("0.10.0", "0.9.0")),
            Status::UpToDate { .. }
        ));
    }

    #[test]
    fn signed_policy_verifies_and_tamper_is_rejected() {
        let (pk, sk) = keypair();
        let body = serde_json::to_vec(&pol("0.2.0", "0.2.0")).unwrap();
        let sig = sign(&sk, &body);
        assert_eq!(verify(&body, &sig, &pk).unwrap().minimum, "0.2.0");
        let tampered = serde_json::to_vec(&pol("0.2.0", "0.1.0")).unwrap();
        assert!(matches!(
            verify(&tampered, &sig, &pk),
            Err(PolicyError::Verify)
        ));
        let (other, _) = keypair();
        assert!(matches!(
            verify(&body, &sig, &other),
            Err(PolicyError::Verify)
        ));
        assert!(matches!(verify(&body, &sig, ""), Err(PolicyError::NoKey)));
    }

    #[test]
    fn minimum_above_version_is_invalid() {
        let (pk, sk) = keypair();
        let body = serde_json::to_vec(&pol("0.2.0", "0.3.0")).unwrap();
        assert!(matches!(
            verify(&body, &sign(&sk, &body), &pk),
            Err(PolicyError::Format(_))
        ));
    }

    #[test]
    fn cache_never_lowers_minimum() {
        let m = merge(Some(pol("0.3.0", "0.3.0")), pol("0.2.0", "0.1.0"));
        assert_eq!((m.version.as_str(), m.minimum.as_str()), ("0.3.0", "0.3.0"));
        let m = merge(Some(pol("0.3.0", "0.1.0")), pol("0.4.0", "0.2.0"));
        assert_eq!((m.version.as_str(), m.minimum.as_str()), ("0.4.0", "0.2.0"));
    }
}

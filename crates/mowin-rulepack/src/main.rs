//! 规则包工具。
//!
//! ```text
//! mowin-rulepack keygen <输出前缀>                 生成 ed25519 密钥（<前缀>.key 私钥、<前缀>.pub 公钥，base64）
//! mowin-rulepack build <规则目录> <版本> <输出.json> [--key <私钥文件> | --dev]
//! mowin-rulepack verify <包.json> <公钥 base64 或 --dev>
//! mowin-rulepack dev-pub                           打印开发密钥公钥
//! ```
//! 私钥也可通过环境变量 `MOWIN_RULEPACK_KEY`（base64）提供，供 CI 使用。

use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use ed25519_dalek::SigningKey;
use mowin_core::rulepack::{verifying_key_from_b64, RulePack, SignedRulePack, Whitelist, FORMAT};
use mowin_core::rules::Rule;
use mowin_core::safety::ProtectedAdditions;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::Path;

/// 开发密钥：由固定种子派生，**只在 debug 构建中被客户端接受**，发行版使用 CI 中的正式密钥。
fn dev_key() -> SigningKey {
    let seed: [u8; 32] = Sha256::digest(b"mocleanbot-dev-rulepack-key-INSECURE").into();
    SigningKey::from_bytes(&seed)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SourceFile {
    rule: Vec<Rule>,
    whitelist: Option<Whitelist>,
    protected: Option<ProtectedAdditions>,
}

fn load_dir(dir: &Path) -> Result<(Vec<Rule>, Whitelist, ProtectedAdditions)> {
    let mut rules = vec![];
    let mut wl = Whitelist::default();
    let mut pr = ProtectedAdditions::default();
    let mut files: Vec<_> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    files.sort();
    for p in files {
        let text = std::fs::read_to_string(&p)?;
        let src: SourceFile =
            toml::from_str(&text).with_context(|| format!("解析 {} 失败", p.display()))?;
        rules.extend(src.rule);
        if let Some(w) = src.whitelist {
            wl.signers.extend(w.signers);
            wl.sha256.extend(w.sha256);
        }
        if let Some(x) = src.protected {
            pr.processes.extend(x.processes);
            pr.services.extend(x.services);
            pr.path_prefixes.extend(x.path_prefixes);
        }
    }
    let mut ids: Vec<&str> = rules.iter().map(|r| r.id.as_str()).collect();
    ids.sort();
    if let Some(w) = ids.windows(2).find(|w| w[0] == w[1]) {
        bail!("规则 ID 重复：{}", w[0]);
    }
    Ok((rules, wl, pr))
}

fn read_key(arg: Option<&str>) -> Result<SigningKey> {
    let b64 = match arg {
        Some("--dev") => return Ok(dev_key()),
        Some(path) => std::fs::read_to_string(path)?,
        None => std::env::var("MOWIN_RULEPACK_KEY")
            .context("需要 --key <文件>、--dev 或环境变量 MOWIN_RULEPACK_KEY")?,
    };
    let raw: [u8; 32] = B64
        .decode(b64.trim())?
        .try_into()
        .map_err(|_| anyhow::anyhow!("私钥长度不是 32 字节"))?;
    Ok(SigningKey::from_bytes(&raw))
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["keygen", prefix] => {
            let k = SigningKey::generate(&mut rand::rngs::OsRng);
            std::fs::write(format!("{prefix}.key"), B64.encode(k.to_bytes()))?;
            std::fs::write(
                format!("{prefix}.pub"),
                B64.encode(k.verifying_key().to_bytes()),
            )?;
            println!("已生成 {prefix}.key（私钥，妥善保管）与 {prefix}.pub");
        }
        ["dev-pub"] => println!("{}", B64.encode(dev_key().verifying_key().to_bytes())),
        ["build", dir, version, out, rest @ ..] => {
            let key = match rest {
                ["--key", path] => read_key(Some(path))?,
                ["--dev"] => read_key(Some("--dev"))?,
                [] => read_key(None)?,
                _ => bail!("未知参数 {rest:?}"),
            };
            let (rules, whitelist, protected) = load_dir(Path::new(dir))?;
            let created_at = time::OffsetDateTime::now_utc()
                .format(&time::format_description::well_known::Rfc3339)?;
            let pack = RulePack {
                format: FORMAT,
                version: version.to_string(),
                created_at,
                whitelist,
                protected,
                rules,
            };
            pack.compile().context("规则编译失败")?;
            let key_id = if rest == ["--dev"] { "dev" } else { "release" };
            let signed = pack.sign(&key, key_id)?;
            std::fs::write(out, serde_json::to_string_pretty(&signed)?)?;
            println!("已生成 {out}：{} 条规则，版本 {version}", pack.rules.len());
        }
        ["verify", file, key] => {
            let vk = if *key == "--dev" {
                dev_key().verifying_key()
            } else {
                verifying_key_from_b64(key)?
            };
            let signed: SignedRulePack = serde_json::from_str(&std::fs::read_to_string(file)?)?;
            let pack = signed.verify(&vk, None)?;
            println!(
                "签名有效：版本 {}，{} 条规则",
                pack.version,
                pack.rules.len()
            );
        }
        _ => {
            eprintln!("用法见源码文档：keygen | dev-pub | build | verify");
            std::process::exit(2);
        }
    }
    Ok(())
}

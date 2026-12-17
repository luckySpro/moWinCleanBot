//! Chromium 系浏览器（Chrome、Edge、360、QQ 等）Preferences 与 Firefox prefs.js 解析。

use mowin_core::model::{Finding, ItemKind};
use serde_json::Value;

/// 从 URL 取主机名。
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest
        .split(['/', '?', '#', ':'])
        .next()?
        .to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

fn finding(browser: &str, profile: &str, setting: &str, value: &str, prefs_path: &str) -> Finding {
    let mut f = Finding::new(
        ItemKind::BrowserSetting,
        format!("{prefs_path}#{setting}"),
        format!("{browser} {setting}"),
    );
    f.extra.insert("browser".into(), browser.into());
    f.extra.insert("profile".into(), profile.into());
    f.extra.insert("setting".into(), setting.into());
    f.extra.insert("value".into(), value.into());
    if let Some(h) = host_of(value) {
        f.extra.insert(
            if setting == "search" {
                "search_host"
            } else {
                "homepage_host"
            }
            .into(),
            h,
        );
    }
    f
}

/// 解析 Chromium `Preferences`，输出主页、启动页、搜索引擎与非商店扩展。
pub fn chromium_findings(
    browser: &str,
    profile: &str,
    prefs_path: &str,
    json: &str,
) -> Vec<Finding> {
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return vec![];
    };
    let mut out = vec![];
    let homepage_is_ntp = v
        .pointer("/homepage_is_newtabpage")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    if let Some(h) = v.pointer("/homepage").and_then(Value::as_str) {
        if !homepage_is_ntp && !h.is_empty() {
            out.push(finding(browser, profile, "homepage", h, prefs_path));
        }
    }
    // restore_on_startup: 4 = 打开特定网页
    if v.pointer("/session/restore_on_startup")
        .and_then(Value::as_i64)
        == Some(4)
    {
        if let Some(urls) = v.pointer("/session/startup_urls").and_then(Value::as_array) {
            for u in urls.iter().filter_map(Value::as_str) {
                out.push(finding(browser, profile, "startup_urls", u, prefs_path));
            }
        }
    }
    if let Some(s) = v
        .pointer("/default_search_provider_data/template_url_data/url")
        .and_then(Value::as_str)
    {
        let host = host_of(s).unwrap_or_default();
        let known = [
            "google.",
            "bing.com",
            "baidu.com",
            "sogou.com",
            "so.com",
            "duckduckgo.com",
            "yandex.",
        ];
        if !known.iter().any(|k| host.contains(k)) {
            out.push(finding(browser, profile, "search", s, prefs_path));
        }
    }
    if let Some(exts) = v.pointer("/extensions/settings").and_then(Value::as_object) {
        for (id, e) in exts {
            let from_store = e
                .get("from_webstore")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let location = e.get("location").and_then(Value::as_i64).unwrap_or(0);
            // location 5 = 组件扩展（浏览器自带），10 = 外部组件
            if from_store || location == 5 || location == 10 {
                continue;
            }
            let name = e
                .pointer("/manifest/name")
                .and_then(Value::as_str)
                .unwrap_or(id);
            let mut f = Finding::new(
                ItemKind::BrowserExtension,
                format!("{prefs_path}#ext:{id}"),
                name,
            );
            f.extra.insert("browser".into(), browser.into());
            f.extra.insert("profile".into(), profile.into());
            f.extra.insert("extension_id".into(), id.clone());
            f.extra.insert("location".into(), location.to_string());
            if let Some(p) = e.get("path").and_then(Value::as_str) {
                f.target = Some(p.into());
            }
            out.push(f);
        }
    }
    out
}

/// 解析 Firefox `prefs.js` 的主页设置。
pub fn firefox_findings(profile: &str, prefs_path: &str, content: &str) -> Vec<Finding> {
    let re = regex::Regex::new(r#"user_pref\("browser\.startup\.homepage",\s*"([^"]*)"\)"#)
        .expect("valid regex");
    re.captures_iter(content)
        .filter_map(|c| c.get(1).map(|m| m.as_str().to_string()))
        .filter(|u| !u.is_empty() && !u.starts_with("about:"))
        .map(|u| finding("firefox", profile, "homepage", &u, prefs_path))
        .collect()
}

/// 把 Chromium Preferences 中的某项恢复为默认值，返回新 JSON。
/// 注意：Chrome 用 Secure Preferences 里的 HMAC 保护这些字段，改完后浏览器会提示「设置已被重置」并回到默认值，这正是我们要的效果。
pub fn chromium_reset(json: &str, setting: &str) -> Result<String, serde_json::Error> {
    let mut v: Value = serde_json::from_str(json)?;
    match setting {
        "homepage" => {
            v["homepage_is_newtabpage"] = Value::Bool(true);
            if let Some(o) = v.as_object_mut() {
                o.remove("homepage");
            }
        }
        "startup_urls" => {
            v["session"]["restore_on_startup"] = Value::from(5);
            v["session"]["startup_urls"] = Value::Array(vec![]);
        }
        "search" => {
            if let Some(o) = v.as_object_mut() {
                o.remove("default_search_provider_data");
            }
        }
        "new_tab" => {
            if let Some(o) = v.as_object_mut() {
                o.remove("ntp");
            }
        }
        _ => {}
    }
    serde_json::to_string(&v)
}

/// 从 Chromium Preferences 删除扩展登记，返回新 JSON。
pub fn chromium_remove_extension(json: &str, id: &str) -> Result<String, serde_json::Error> {
    let mut v: Value = serde_json::from_str(json)?;
    if let Some(o) = v
        .pointer_mut("/extensions/settings")
        .and_then(Value::as_object_mut)
    {
        o.remove(id);
    }
    serde_json::to_string(&v)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFS: &str = r#"{
      "homepage": "https://hao.example.com/?tn=88", "homepage_is_newtabpage": false,
      "session": {"restore_on_startup": 4, "startup_urls": ["https://hao.example.com/"]},
      "default_search_provider_data": {"template_url_data": {"url": "https://s.example.net/s?q={searchTerms}"}},
      "extensions": {"settings": {
        "aaaa": {"from_webstore": true, "manifest": {"name": "AdBlock"}},
        "bbbb": {"from_webstore": false, "location": 4, "path": "C:\\x\\ext", "manifest": {"name": "Shopping Helper"}},
        "cccc": {"location": 5}
      }}
    }"#;

    #[test]
    fn finds_hijacks() {
        let f = chromium_findings("chrome", "Default", "prefs", PREFS);
        let kinds: Vec<_> = f
            .iter()
            .map(|x| {
                x.extra
                    .get("setting")
                    .cloned()
                    .unwrap_or_else(|| "ext".into())
            })
            .collect();
        assert_eq!(kinds, vec!["homepage", "startup_urls", "search", "ext"]);
        assert_eq!(f[0].extra["homepage_host"], "hao.example.com");
        assert_eq!(f[3].name, "Shopping Helper");
    }

    #[test]
    fn clean_profile_has_no_findings() {
        let clean = r#"{"homepage_is_newtabpage": true, "session": {"restore_on_startup": 1},
            "default_search_provider_data": {"template_url_data": {"url": "https://www.google.com/search?q={searchTerms}"}}}"#;
        assert!(chromium_findings("edge", "Default", "p", clean).is_empty());
    }

    #[test]
    fn reset_and_remove() {
        let n = chromium_reset(PREFS, "homepage").unwrap();
        assert!(chromium_findings("c", "D", "p", &n).iter().all(|f| f
            .extra
            .get("setting")
            .map(String::as_str)
            != Some("homepage")));
        let n = chromium_remove_extension(PREFS, "bbbb").unwrap();
        assert!(!n.contains("Shopping Helper"));
    }

    #[test]
    fn firefox() {
        let c = r#"user_pref("browser.startup.homepage", "https://hao.example.com");"#;
        assert_eq!(firefox_findings("p", "prefs.js", c).len(), 1);
        assert!(firefox_findings(
            "p",
            "x",
            r#"user_pref("browser.startup.homepage", "about:home");"#
        )
        .is_empty());
    }
}

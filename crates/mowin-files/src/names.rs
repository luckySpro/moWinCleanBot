//! 从文件名里剥离复制、版本、日期标记，得到用于归组的「核心名」。

use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parsed {
    /// 去掉标记后的显示名
    pub title: String,
    /// 归组用：小写、去空白和连接符
    pub key: String,
    pub copy: bool,
    pub version: Option<Vec<u32>>,
    pub is_final: bool,
    pub date: bool,
    pub marks: Vec<String>,
}

fn re(s: &str) -> Regex {
    Regex::new(s).expect("内置正则")
}

static PREFIX: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)^(?:copy of\s+|(?:复件|副本|複本)\s*(?:[(（]\d{1,2}[)）])?[\s_-]+)"));
static COPY: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)(?:[(（]\d{1,2}[)）]|(?:副本|複本|拷贝|拷貝|コピー|\bcopy)\s*\d{0,2})$")
});
static VERSION: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)(?:(?:^|[^a-z])(?P<m>(?:v|ver|version|rev)[\s._]?(?P<n>\d{1,3}(?:\.\d{1,3}){0,3}))|(?P<m2>版本\s*(?P<n2>\d{1,3}(?:\.\d{1,3}){0,3}))|(?P<m3>第?(?P<n3>\d{1,2}|[一二三四五六七八九十])[版稿])|(?P<m4>(?:修改|修订|修訂|改)(?P<n4>\d{1,2})))$",
    )
});
static FINAL: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)(?:(?:最终|最終|最后|最後)(?:版|稿)?|终版|終版|终稿|終稿|定稿|定版|(?:^|[^a-z])(?P<w>final))$",
    )
});
static WORD: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)(?:最新版?|新版|旧版|舊版|(?:已)?修改(?:版|稿|后|後)?|修订(?:版|稿)?|修訂(?:版|稿)?|修正版|改訂版|草稿|初稿|初版|下書き|备份|備份|バックアップ|(?:^|[^a-z])(?P<w>draft|new|old|latest|backup|bak|updated|revised))$",
    )
});
static DATE: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?:(?P<a>(?:19|20)\d{2}[-_.年]?(?:0?[1-9]|1[0-2])[-_.月](?:0?[1-9]|[12]\d|3[01])日?)|(?P<b>(?:19|20)\d{2}(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01]))|(?P<c>(?:19|20)\d{2}[-_.年](?:0?[1-9]|1[0-2])月?)|[^\d](?P<d>(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01])))$",
    )
});
static CAMERA: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(?i)^(?:img|dsc|dscn|dscf|pic|vid|mov|mvimg|pano|gopr|photo|image|图片|圖片|微信图片|wx_camera|mmexport|screenshot|屏幕截图|螢幕擷取畫面|p)?[\s_-]*[\d\s_-]*$",
    )
});

const TRIM: &[char] = &[
    ' ', '_', '-', '—', '–', '.', '·', '+', '(', '（', '[', '【', '\u{3000}',
];
const CLOSE: &[char] = &[')', '）', ']', '】'];

fn cn(n: &str) -> Option<u32> {
    n.parse().ok().or_else(|| {
        "一二三四五六七八九十"
            .chars()
            .position(|c| n.starts_with(c))
            .map(|i| i as u32 + 1)
    })
}

/// `stem` 为不含扩展名的文件名。
pub fn parse(stem: &str) -> Parsed {
    let mut p = Parsed::default();
    let mut s = stem.trim().to_string();
    if let Some(m) = PREFIX.find(&s) {
        if m.end() < s.len() {
            p.copy = true;
            p.marks.push(m.as_str().trim().to_string());
            s = s[m.end()..].to_string();
        }
    }
    loop {
        // 「(1)」要带着括号识别，其余标记允许写在括号里：（最终版）
        let (cut, mark) = if let Some(m) = COPY.find(&s) {
            p.copy = true;
            (m.start(), m.as_str().to_string())
        } else {
            let b = s.trim_end_matches(CLOSE);
            if let Some(c) = VERSION.captures(b) {
                let (m, n) = [("m", "n"), ("m2", "n2"), ("m3", "n3"), ("m4", "n4")]
                    .iter()
                    .find_map(|(m, n)| Some((c.name(m)?, c.name(n)?)))
                    .expect("版本分支必有其一");
                let v = n.as_str().split('.').filter_map(cn).collect();
                p.version.get_or_insert(v);
                (m.start(), m.as_str().to_string())
            } else if let Some(c) = FINAL.captures(b) {
                p.is_final = true;
                let m = c.name("w").unwrap_or(c.get(0).expect("整体匹配"));
                (m.start(), m.as_str().to_string())
            } else if let Some(c) = WORD.captures(b) {
                let m = c.name("w").unwrap_or(c.get(0).expect("整体匹配"));
                (m.start(), m.as_str().to_string())
            } else if let Some(m) = DATE
                .captures(b)
                .and_then(|c| ["a", "b", "c", "d"].iter().find_map(|k| c.name(k)))
            {
                p.date = true;
                (m.start(), m.as_str().to_string())
            } else {
                break;
            }
        };
        let rest = s[..cut].trim_end_matches(TRIM);
        // 剥完就没名字了（例如文件就叫「最终版」「20240101」），保留原样
        if key(rest).chars().count() < 2 {
            break;
        }
        p.marks.insert(0, mark.trim().to_string());
        s = rest.to_string();
    }
    p.key = key(&s);
    p.title = s;
    p
}

fn key(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '_' | '-' | '—' | '–' | '·'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// 相机、截图等自动编号的名字：同名不同内容是常态，不提示。
pub fn is_auto_numbered(stem: &str) -> bool {
    CAMERA.is_match(stem)
}

/// 太通用的名字：不同文件夹里同名多半毫无关系，只在同一文件夹内归组。
pub fn is_generic(key: &str) -> bool {
    const G: &[&str] = &[
        "document",
        "doc",
        "untitled",
        "readme",
        "license",
        "changelog",
        "index",
        "cover",
        "folder",
        "thumb",
        "notes",
        "test",
        "setup",
        "install",
        "无标题",
        "未命名",
        "文档",
        "文档1",
        "演示文稿1",
        "工作簿1",
        "book1",
        "document1",
        "presentation1",
        "封面",
        "目录",
        "说明",
        "使用说明",
    ];
    key.starts_with("新建") || key.starts_with("新增") || G.contains(&key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(s: &str) -> String {
        parse(s).key
    }

    #[test]
    fn strips_common_version_marks() {
        for s in [
            "合作方案",
            "合作方案 (1)",
            "合作方案（2）",
            "合作方案 - 副本",
            "合作方案 - 副本 (2)",
            "合作方案 - Copy",
            "Copy of 合作方案",
            "复件 合作方案",
            "合作方案v2",
            "合作方案_V1.3",
            "合作方案-最终版",
            "合作方案（最终版）",
            "合作方案_最终版_改3",
            "合作方案第三版",
            "合作方案二稿",
            "合作方案 final",
            "合作方案20240315",
            "合作方案_2024-03-15",
            "合作方案0315",
            "合作方案(修改版)v2",
        ] {
            assert_eq!(k(s), "合作方案", "{s}");
        }
        assert_eq!(k("Project Plan_FINAL_v2"), "projectplan");
    }

    #[test]
    fn keeps_names_that_only_look_like_marks() {
        assert_eq!(k("第3章"), "第3章");
        assert_eq!(k("photocopy"), "photocopy");
        assert_eq!(k("renew"), "renew");
        assert_eq!(k("semifinal"), "semifinal");
        assert_eq!(k("最终版"), "最终版");
        assert_eq!(k("20240101"), "20240101");
        assert_eq!(k("报告 (2024)"), "报告(2024)");
        assert_ne!(k("第一季度"), k("第二季度"));
    }

    #[test]
    fn reads_version_numbers() {
        assert_eq!(parse("a方案v1.10").version, Some(vec![1, 10]));
        assert_eq!(parse("方案第三版").version, Some(vec![3]));
        let p = parse("方案v2_最终版");
        assert!(p.is_final);
        assert_eq!(p.version, Some(vec![2]));
        assert_eq!(p.marks, ["v2", "最终版"]);
        assert!(parse("日报20240101").date);
    }

    #[test]
    fn camera_names() {
        for s in ["IMG_0001", "DSC01234", "20240101_120000", "0001"] {
            assert!(is_auto_numbered(s), "{s}");
        }
        assert!(!is_auto_numbered("封面图"));
        assert!(!is_auto_numbered("plan2"));
    }
}

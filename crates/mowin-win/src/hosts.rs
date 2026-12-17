//! hosts 文件解析：找出把域名指向非本机默认的条目。

use mowin_core::model::{Finding, ItemKind};

/// 解析 hosts 内容，每个「IP 域名」对生成一个发现项（localhost 默认条目除外）。
pub fn findings(content: &str, path: &str) -> Vec<Finding> {
    let mut out = vec![];
    for (no, raw) in content.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        let mut parts = line.split_whitespace();
        let (Some(ip), hosts) = (parts.next(), parts) else {
            continue;
        };
        for host in hosts {
            let h = host.to_ascii_lowercase();
            if h == "localhost" || h == "localhost.localdomain" || h == "broadcasthost" {
                continue;
            }
            let mut f = Finding::new(ItemKind::Hosts, format!("{path}:{}:{h}", no + 1), &h);
            f.extra.insert("host".into(), h.clone());
            f.extra.insert("ip".into(), ip.into());
            f.extra.insert("line".into(), raw.trim().into());
            out.push(f);
        }
    }
    out
}

/// 删除指定的整行（只删完全相同的行），返回新内容。
pub fn remove_line(content: &str, line: &str) -> String {
    let nl = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut s: String = content
        .lines()
        .filter(|l| l.trim() != line.trim())
        .collect::<Vec<_>>()
        .join(nl);
    if content.ends_with('\n') {
        s.push_str(nl);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_removes() {
        let c = "# comment\r\n127.0.0.1 localhost\r\n0.0.0.0 update.microsoft.com www.huorong.cn # block\r\n\r\n";
        let f = findings(c, "hosts");
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].extra["host"], "update.microsoft.com");
        let n = remove_line(c, &f[0].extra["line"]);
        assert!(!n.contains("update.microsoft.com"));
        assert!(n.contains("127.0.0.1 localhost\r\n"));
    }
}

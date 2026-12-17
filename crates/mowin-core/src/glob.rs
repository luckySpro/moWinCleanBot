//! 极简的 Windows 路径通配：`*` 不跨越 `\`，`**` 跨越任意层级，`?` 匹配单个字符；不区分大小写。

use regex::Regex;

pub(crate) fn compile(pattern: &str) -> Result<Regex, regex::Error> {
    let mut re = String::from("(?i)^");
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '*' if chars.get(i + 1) == Some(&'*') => {
                re.push_str(".*");
                i += 1;
            }
            '*' => re.push_str(r"[^\\]*"),
            '?' => re.push_str(r"[^\\]"),
            '/' => re.push_str(r"\\"),
            c => re.push_str(&regex::escape(&c.to_string())),
        }
        i += 1;
    }
    re.push('$');
    Regex::new(&re)
}

#[cfg(test)]
mod tests {
    use super::compile;

    #[test]
    fn star_does_not_cross_separator() {
        let r = compile(r"%APPDATA%\*\run.exe").unwrap();
        assert!(r.is_match(r"%APPDATA%\kx8\run.exe"));
        assert!(r.is_match(r"%appdata%\KX8\RUN.EXE"));
        assert!(!r.is_match(r"%APPDATA%\a\b\run.exe"));
    }

    #[test]
    fn double_star_crosses() {
        let r = compile(r"%APPDATA%\**\run.exe").unwrap();
        assert!(r.is_match(r"%APPDATA%\a\b\run.exe"));
    }

    #[test]
    fn question_mark_and_escape() {
        let r = compile(r"C:\x?.dll").unwrap();
        assert!(r.is_match(r"c:\x1.dll"));
        assert!(!r.is_match(r"c:\x12.dll"));
        assert!(!compile(r"a.b").unwrap().is_match("axb"));
    }
}

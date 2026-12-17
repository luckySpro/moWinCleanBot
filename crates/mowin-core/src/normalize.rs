//! 路径与命令行的规范化和脱敏。上报云端前必须经过这里：去掉用户名、网址查询串。

use regex::Regex;
use std::sync::OnceLock;

/// 用于规范化的系统目录。由平台层从真实环境变量填充，测试时手工构造。
#[derive(Debug, Clone, Default)]
pub struct PathEnv {
    pub user_profile: String,
    pub app_data: String,
    pub local_app_data: String,
    pub program_data: String,
    pub system_root: String,
    pub program_files: String,
    pub program_files_x86: String,
    pub temp: String,
    pub user_name: String,
}

impl PathEnv {
    /// 典型的 Windows 环境，便于测试。
    pub fn example(user: &str) -> Self {
        PathEnv {
            user_profile: format!(r"C:\Users\{user}"),
            app_data: format!(r"C:\Users\{user}\AppData\Roaming"),
            local_app_data: format!(r"C:\Users\{user}\AppData\Local"),
            program_data: r"C:\ProgramData".into(),
            system_root: r"C:\Windows".into(),
            program_files: r"C:\Program Files".into(),
            program_files_x86: r"C:\Program Files (x86)".into(),
            temp: format!(r"C:\Users\{user}\AppData\Local\Temp"),
            user_name: user.into(),
        }
    }

    /// 由长到短的「目录 → 变量名」映射，保证最具体的前缀先替换。
    fn table(&self) -> Vec<(&str, &'static str)> {
        let mut t = vec![
            (self.temp.as_str(), "%TEMP%"),
            (self.local_app_data.as_str(), "%LOCALAPPDATA%"),
            (self.app_data.as_str(), "%APPDATA%"),
            (self.user_profile.as_str(), "%USERPROFILE%"),
            (self.program_data.as_str(), "%PROGRAMDATA%"),
            (self.program_files_x86.as_str(), "%PROGRAMFILES(X86)%"),
            (self.program_files.as_str(), "%PROGRAMFILES%"),
            (self.system_root.as_str(), "%SYSTEMROOT%"),
        ];
        t.retain(|(p, _)| !p.is_empty());
        t.sort_by_key(|(p, _)| std::cmp::Reverse(p.len()));
        t
    }

    /// 把真实路径变成 `%APPDATA%\x\y.exe` 形式；用户名不会出现在结果里。
    pub fn normalize_path(&self, path: &str) -> String {
        let path = path.trim().trim_matches('"').replace('/', "\\");
        let path = strip_nt_prefix(&path);
        let lower = path.to_lowercase();
        for (prefix, var) in self.table() {
            let pl = prefix.to_lowercase();
            if lower == pl {
                return var.to_string();
            }
            if lower.starts_with(&pl) && lower[pl.len()..].starts_with('\\') {
                return format!("{var}{}", &path[prefix.len()..]);
            }
        }
        self.scrub_user(&path)
    }

    /// 把 `%APPDATA%\x` 展开成真实路径（执行动作前使用）。
    pub fn expand(&self, path: &str) -> String {
        let mut out = path.to_string();
        for (real, var) in self.table() {
            if let Some(pos) = out.to_uppercase().find(var) {
                out.replace_range(pos..pos + var.len(), real);
            }
        }
        out
    }

    fn scrub_user(&self, s: &str) -> String {
        if self.user_name.is_empty() {
            return s.to_string();
        }
        let re = Regex::new(&format!(
            r"(?i)\\users\\{}(\\|$)",
            regex::escape(&self.user_name)
        ))
        .expect("valid regex");
        re.replace_all(s, r"\Users\%USERNAME%$1").into_owned()
    }

    /// 命令行脱敏：路径规范化、去掉网址查询串、去掉用户名。
    pub fn sanitize_command_line(&self, cmd: &str) -> String {
        static URL_QUERY: OnceLock<Regex> = OnceLock::new();
        let url = URL_QUERY.get_or_init(|| {
            Regex::new(r#"(?i)(https?://[^\s"?#]+)[?#][^\s"]*"#).expect("valid regex")
        });
        let mut out = url.replace_all(cmd, "$1").into_owned();
        for (real, var) in self.table() {
            out = replace_ci(&out, real, var);
        }
        self.scrub_user(&out)
    }

    /// 路径是否在用户可写的常见落地目录（AppData、Temp、ProgramData、用户目录）。
    pub fn is_user_writable_location(&self, path: &str) -> bool {
        let n = self.normalize_path(path).to_uppercase();
        [
            "%TEMP%",
            "%LOCALAPPDATA%",
            "%APPDATA%",
            "%USERPROFILE%",
            "%PROGRAMDATA%",
        ]
        .iter()
        .any(|v| n.starts_with(v))
            || n.contains(r"\USERS\%USERNAME%")
    }

    /// 路径是否位于 Windows 系统目录下。
    pub fn is_system_path(&self, path: &str) -> bool {
        self.normalize_path(path)
            .to_uppercase()
            .starts_with("%SYSTEMROOT%")
    }
}

fn strip_nt_prefix(p: &str) -> String {
    for pre in [r"\\?\", r"\??\"] {
        if let Some(rest) = p.strip_prefix(pre) {
            return rest.to_string();
        }
    }
    p.to_string()
}

fn replace_ci(haystack: &str, needle: &str, with: &str) -> String {
    if needle.is_empty() {
        return haystack.to_string();
    }
    let re = Regex::new(&format!("(?i){}", regex::escape(needle))).expect("valid regex");
    re.replace_all(haystack, regex::NoExpand(with)).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_hides_user_name() {
        let env = PathEnv::example("Dicky");
        assert_eq!(
            env.normalize_path(r"C:\Users\Dicky\AppData\Roaming\kx8\run.exe"),
            r"%APPDATA%\kx8\run.exe"
        );
        assert_eq!(
            env.normalize_path(r"c:\users\dicky\appdata\local\temp\a.exe"),
            r"%TEMP%\a.exe"
        );
        assert_eq!(
            env.normalize_path(r#""C:\Windows\System32\svchost.exe""#),
            r"%SYSTEMROOT%\System32\svchost.exe"
        );
        assert_eq!(
            env.normalize_path(r"\??\C:\Program Files (x86)\X\x.exe"),
            r"%PROGRAMFILES(X86)%\X\x.exe"
        );
        assert_eq!(
            env.normalize_path(r"D:\Users\Dicky\x.exe"),
            r"D:\Users\%USERNAME%\x.exe"
        );
    }

    #[test]
    fn prefix_must_end_at_separator() {
        let env = PathEnv::example("Dicky");
        // C:\Windows2 不是 C:\Windows 的子目录
        assert_eq!(
            env.normalize_path(r"C:\Windows2\a.exe"),
            r"C:\Windows2\a.exe"
        );
    }

    #[test]
    fn expand_round_trips() {
        let env = PathEnv::example("Dicky");
        let real = r"C:\Users\Dicky\AppData\Roaming\kx8\run.exe";
        assert_eq!(env.expand(&env.normalize_path(real)), real);
    }

    #[test]
    fn command_line_is_scrubbed() {
        let env = PathEnv::example("Dicky");
        let cmd = r#""C:\Program Files\Google\Chrome\Application\chrome.exe" https://hao.example.com/?tn=88_dicky&u=Dicky C:\Users\Dicky\x"#;
        let s = env.sanitize_command_line(cmd);
        assert!(!s.to_lowercase().contains("dicky"), "{s}");
        assert!(s.contains("https://hao.example.com/"));
        assert!(s.contains(r"%PROGRAMFILES%\Google"));
    }

    #[test]
    fn writable_locations() {
        let env = PathEnv::example("u");
        assert!(env.is_user_writable_location(r"C:\Users\u\AppData\Roaming\x.exe"));
        assert!(env.is_user_writable_location(r"C:\ProgramData\x.exe"));
        assert!(!env.is_user_writable_location(r"C:\Program Files\x.exe"));
        assert!(env.is_system_path(r"C:\Windows\System32\x.exe"));
    }
}

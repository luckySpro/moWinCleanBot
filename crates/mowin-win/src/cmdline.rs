//! 从命令行中解析出真正被执行的文件路径（纯函数，可测试）。

/// 展开 `%VAR%`，变量由 `lookup` 提供（不区分大小写）。
pub fn expand_env(s: &str, lookup: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let name = &after[..end];
                match lookup(name) {
                    Some(v) => out.push_str(&v),
                    None => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

const HOSTS: &[&str] = &[
    "rundll32.exe",
    "regsvr32.exe",
    "mshta.exe",
    "wscript.exe",
    "cscript.exe",
    "powershell.exe",
    "pwsh.exe",
    "cmd.exe",
];

/// 把命令行拆成「可执行文件」和「参数」两部分（不展开环境变量）。
pub fn split_command(cmd: &str) -> Option<(String, String)> {
    let cmd = cmd.trim();
    if let Some(rest) = cmd.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some((rest[..end].to_string(), rest[end + 1..].trim().to_string()));
    }
    if cmd.is_empty() {
        return None;
    }
    let lower = cmd.to_ascii_lowercase();
    // 无引号且含空格的路径：取到第一个可执行扩展名为止
    let cut = [".exe", ".com", ".bat", ".cmd", ".dll", ".scr"]
        .iter()
        .filter_map(|ext| lower.find(ext).map(|i| i + ext.len()))
        .min()
        .unwrap_or_else(|| cmd.find(' ').unwrap_or(cmd.len()));
    Some((cmd[..cut].to_string(), cmd[cut..].trim().to_string()))
}

/// 提取命令行中的可执行文件；如果是 rundll32/wscript 等宿主程序，返回它加载的脚本或 DLL。
pub fn target_of(cmd: &str, lookup: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let cmd = expand_env(cmd.trim(), lookup);
    let cmd = cmd.strip_prefix(r"\??\").unwrap_or(&cmd).to_string();
    let (exe, args) = split_command(&cmd)?;
    let exe_name = exe.rsplit('\\').next().unwrap_or(&exe).to_ascii_lowercase();
    if HOSTS.contains(&exe_name.as_str()) && !args.is_empty() {
        // rundll32 "C:\x\a.dll",Entry  /  wscript "C:\x\a.vbs"  /  regsvr32 /s C:\x\a.dll
        let first = args
            .split_whitespace()
            .find(|a| !a.starts_with('/') && !a.starts_with('-'))?;
        let first = if let Some(r) = args.strip_prefix('"') {
            r.split('"').next()?
        } else {
            first
        };
        let path = first.split(',').next()?.trim_matches('"');
        if path.contains('\\') {
            return Some(path.to_string());
        }
    }
    Some(absolutize(&exe, lookup))
}

/// 服务和计划任务里常见的省略写法补成完整路径：
/// `\SystemRoot\System32\x.exe`、`system32\x.exe`、`x.exe`（系统从 System32 查找）。
fn absolutize(exe: &str, lookup: &dyn Fn(&str) -> Option<String>) -> String {
    let Some(root) = lookup("SystemRoot") else {
        return exe.to_string();
    };
    let lower = exe.to_ascii_lowercase();
    if lower.starts_with(r"\systemroot\") {
        return format!("{root}{}", &exe[r"\systemroot".len()..]);
    }
    if lower.starts_with(r"system32\") || lower.starts_with(r"syswow64\") {
        return format!(r"{root}\{exe}");
    }
    if !exe.contains(['\\', '/', ':', '%']) {
        let ext = if exe.contains('.') { "" } else { ".exe" };
        return format!(r"{root}\System32\{exe}{ext}");
    }
    exe.to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn split_uninstall_commands() {
        use super::split_command as sc;
        assert_eq!(
            sc(r#""C:\Program Files\360\uninst.exe" /S"#).unwrap(),
            (r"C:\Program Files\360\uninst.exe".into(), "/S".into())
        );
        assert_eq!(
            sc("MsiExec.exe /X{1234}").unwrap(),
            ("MsiExec.exe".into(), "/X{1234}".into())
        );
        assert_eq!(
            sc(r"C:\Program Files\A B\un.exe --x").unwrap(),
            (r"C:\Program Files\A B\un.exe".into(), "--x".into())
        );
        assert!(sc("  ").is_none());
    }

    use super::*;

    fn env(name: &str) -> Option<String> {
        match name.to_ascii_uppercase().as_str() {
            "APPDATA" => Some(r"C:\Users\u\AppData\Roaming".into()),
            "SYSTEMROOT" => Some(r"C:\Windows".into()),
            _ => None,
        }
    }

    #[test]
    fn expands() {
        assert_eq!(
            expand_env(r"%APPDATA%\x %NOPE% 100%", &env),
            r"C:\Users\u\AppData\Roaming\x %NOPE% 100%"
        );
    }

    #[test]
    fn targets() {
        assert_eq!(
            target_of(r#""C:\Program Files\A B\a.exe" -x"#, &env).unwrap(),
            r"C:\Program Files\A B\a.exe"
        );
        assert_eq!(
            target_of(r"C:\Program Files\A B\a.exe -x", &env).unwrap(),
            r"C:\Program Files\A B\a.exe"
        );
        assert_eq!(
            target_of(r"%APPDATA%\kx8\run.exe", &env).unwrap(),
            r"C:\Users\u\AppData\Roaming\kx8\run.exe"
        );
        assert_eq!(
            target_of(r#"rundll32.exe "C:\x\evil.dll",Start"#, &env).unwrap(),
            r"C:\x\evil.dll"
        );
        assert_eq!(
            target_of(
                r"%SystemRoot%\system32\rundll32.exe C:\x\evil.dll,Start",
                &env
            )
            .unwrap(),
            r"C:\x\evil.dll"
        );
        assert_eq!(
            target_of(r"wscript.exe //B C:\x\a.vbs", &env).unwrap(),
            r"C:\x\a.vbs"
        );
        for (cmd, want) in [
            (
                r"\SystemRoot\System32\a.exe -k",
                r"C:\Windows\System32\a.exe",
            ),
            (r"system32\b.exe", r"C:\Windows\system32\b.exe"),
            (
                "BthUdTask.exe $(Arg0)",
                r"C:\Windows\System32\BthUdTask.exe",
            ),
            ("sc start x", r"C:\Windows\System32\sc.exe"),
        ] {
            assert_eq!(target_of(cmd, &env).unwrap(), want);
        }
        assert_eq!(
            target_of(r"\??\C:\Windows\x.sys", &env).unwrap(),
            r"C:\Windows\x.sys"
        );
    }
}

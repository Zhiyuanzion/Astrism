//! Sanitize probe diagnostics before they are shown by the desktop application.
use crate::find_agent_executable as command_on_path;
use serde_json::Value;
use std::path::Path;
pub fn read_json_file(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn strip_ansi_escapes(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

fn redact_urls(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let rest = &input[i..];
        let lower = rest.to_ascii_lowercase();
        let scheme_len = ["https://", "http://", "wss://", "ws://"]
            .into_iter()
            .find(|s| lower.starts_with(s))
            .map(str::len);
        if let Some(len) = scheme_len {
            out.push_str("[url]");
            i += len;
            while i < input.len() {
                let ch = input[i..].chars().next().unwrap();
                if ch.is_whitespace() || matches!(ch, '"' | '\'' | '<' | '>' | ')' | ']' | '}' | ',' | ';') {
                    break;
                }
                i += ch.len_utf8();
            }
            continue;
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_token_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '+' | '/' | '=')
}

fn redact_secrets(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let rest = &input[i..];
        let lower = rest.to_ascii_lowercase();

        // Bearer <token>
        if lower.starts_with("bearer ") && (i == 0 || !input[..i].chars().next_back().unwrap_or(' ').is_ascii_alphanumeric()) {
            let prefix_len = "bearer ".len();
            out.push_str(&rest[..prefix_len]);
            i += prefix_len;
            while i < input.len() && input[i..].chars().next().unwrap().is_whitespace() {
                let ch = input[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
            let start = i;
            while i < input.len() && is_token_char(input[i..].chars().next().unwrap()) {
                i += input[i..].chars().next().unwrap().len_utf8();
            }
            if i > start {
                out.push_str("[redacted]");
            }
            continue;
        }

        // key=value / key: value for common secret names
        let key_match = [
            "api_key",
            "api-key",
            "apikey",
            "access_token",
            "auth_token",
            "token",
            "secret",
            "password",
            "authorization",
        ]
        .into_iter()
        .find(|k| lower.starts_with(k));
        if let Some(key) = key_match {
            let prev_ok = i == 0 || {
                let prev = input[..i].chars().next_back().unwrap();
                !prev.is_ascii_alphanumeric() && prev != '_' && prev != '-'
            };
            if prev_ok {
                let after = &rest[key.len()..];
                let sep_len = if let Some(stripped) = after.strip_prefix('=') {
                    let ws = stripped.len() - stripped.trim_start().len();
                    Some(1 + ws)
                } else if let Some(stripped) = after.strip_prefix(':') {
                    let ws = stripped.len() - stripped.trim_start().len();
                    Some(1 + ws)
                } else {
                    None
                };
                if let Some(sep_len) = sep_len {
                    let head_len = key.len() + sep_len;
                    let val_slice = &rest[head_len..];
                    let val_lower = val_slice.to_ascii_lowercase();
                    if key == "authorization"
                        && (val_lower.starts_with("bearer ") || val_lower.starts_with("basic "))
                    {
                        let scheme_len = val_slice.find(' ').unwrap_or(0) + 1;
                        out.push_str(&rest[..head_len + scheme_len]);
                        i += head_len + scheme_len;
                        while i < input.len() && input[i..].chars().next().unwrap().is_whitespace() {
                            let ch = input[i..].chars().next().unwrap();
                            out.push(ch);
                            i += ch.len_utf8();
                        }
                        let val_start = i;
                        while i < input.len() && is_token_char(input[i..].chars().next().unwrap()) {
                            i += input[i..].chars().next().unwrap().len_utf8();
                        }
                        if i > val_start {
                            out.push_str("[redacted]");
                        }
                        continue;
                    }
                    out.push_str(&rest[..head_len]);
                    i += head_len;
                    if let Some(q) = input[i..].chars().next().filter(|c| *c == '"' || *c == '\'') {
                        out.push(q);
                        i += q.len_utf8();
                        let val_start = i;
                        while i < input.len() && !input[i..].starts_with(q) {
                            i += input[i..].chars().next().unwrap().len_utf8();
                        }
                        if i > val_start {
                            out.push_str("[redacted]");
                        }
                        if i < input.len() {
                            out.push(q);
                            i += q.len_utf8();
                        }
                    } else {
                        let val_start = i;
                        while i < input.len() {
                            let ch = input[i..].chars().next().unwrap();
                            if ch.is_whitespace() || matches!(ch, '"' | '\'' | ',' | ';' | ')' | ']' | '}') {
                                break;
                            }
                            i += ch.len_utf8();
                        }
                        if i > val_start {
                            out.push_str("[redacted]");
                        }
                    }
                    continue;
                }
            }
        }

        // Prefixed API keys (sk-, AIza, ghp_, gho_, xoxb-, AKIA)
        let prefixed = ["sk-", "AIza", "ghp_", "gho_", "xoxb-", "AKIA"]
            .into_iter()
            .find(|p| rest.starts_with(p));
        if let Some(prefix) = prefixed {
            let prev_ok = i == 0 || !is_token_char(input[..i].chars().next_back().unwrap());
            if prev_ok {
                let mut end = i + prefix.len();
                while end < input.len() {
                    let ch = input[end..].chars().next().unwrap();
                    if !(ch.is_ascii_alphanumeric() || ch == '-' || ch == '_') {
                        break;
                    }
                    end += ch.len_utf8();
                }
                if end - (i + prefix.len()) >= 8 {
                    out.push_str("[redacted]");
                    i = end;
                    continue;
                }
            }
        }

        let ch = rest.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn sanitize_catalog_warning(raw: &str) -> String {
    const MAX_CHARS: usize = 160;
    let first_line = raw
        .lines()
        .map(strip_ansi_escapes)
        .map(|l| l.trim().to_string())
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    if first_line.is_empty() {
        return String::new();
    }
    let redacted = redact_secrets(&redact_urls(&first_line));
    let collapsed = redacted.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= MAX_CHARS {
        collapsed
    } else {
        let mut s: String = collapsed.chars().take(MAX_CHARS - 1).collect();
        s.push('…');
        s
    }
}

fn is_auth_failure_text(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "please sign in",
        "not signed in",
        "not logged in",
        "login required",
        "please log in",
        "unauthorized",
        "unauthenticated",
        "invalid api key",
        "invalid_api_key",
        "missing api key",
        "authentication failed",
        "auth failed",
        "auth required",
        "re-authenticate",
        "token expired",
        "401 unauthorized",
        "status 401",
        "http 401",
        "error: 401",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub fn classify_catalog_problem(io_not_found: bool, timed_out: bool, exit_ok: bool, text: &str) -> &'static str {
    if timed_out {
        return "timeout";
    }
    if io_not_found {
        return "missing";
    }
    if is_auth_failure_text(text) {
        return "auth";
    }
    if !exit_ok {
        return "failed";
    }
    "empty"
}

pub fn classify_process_error(err: &str) -> &'static str {
    let lower = err.to_ascii_lowercase();
    if lower.contains("timeout") || lower.contains("timed out") || err.contains("超时") {
        return "timeout";
    }
    if lower.contains("not found")
        || lower.contains("no such file")
        || lower.contains("os error 2")
        || lower.contains("os error 3")
        || err.contains("未找到")
    {
        return "missing";
    }
    if is_auth_failure_text(err) {
        return "auth";
    }
    "failed"
}

pub fn build_catalog_warning(agent_label: &str, problem: &str, detail: &str) -> String {
    let sanitized = sanitize_catalog_warning(detail);
    match problem {
        "missing" => format!("{agent_label} CLI 未安装或不在 PATH 中"),
        "timeout" => format!("读取 {agent_label} 模型列表超时，请检查网络或代理后重试"),
        "auth" => {
            if sanitized.is_empty() {
                format!("{agent_label} 需要登录，请完成登录后刷新")
            } else {
                format!("{agent_label} 需要登录或鉴权：{sanitized}")
            }
        }
        "empty" => {
            if sanitized.is_empty() {
                format!("{agent_label} 未返回可用模型，请检查本地配置或刷新重试")
            } else {
                format!("{agent_label} 未返回可用模型：{sanitized}")
            }
        }
        _ => {
            if sanitized.is_empty() {
                format!("读取 {agent_label} 模型列表失败，请检查本地 CLI 配置")
            } else {
                format!("读取 {agent_label} 模型列表失败：{sanitized}")
            }
        }
    }
}

pub fn resolve_command_program(program: &str) -> String {
    if Path::new(program).components().count() == 1 {
        command_on_path(program).unwrap_or_else(|| program.to_string())
    } else {
        program.to_string()
    }
}

pub fn combine_probe_text(stderr: &str, stdout: &str) -> String {
    let se = stderr.trim();
    let so = stdout.trim();
    match (se.is_empty(), so.is_empty()) {
        (true, true) => String::new(),
        (false, true) => se.to_string(),
        (true, false) => so.to_string(),
        (false, false) => format!("{se}\n{so}"),
    }
}

pub fn pick_probe_detail(stderr: &str, stdout: &str) -> String {
    let first_err = sanitize_catalog_warning(stderr);
    if !first_err.is_empty() {
        return first_err;
    }
    sanitize_catalog_warning(stdout)
}

pub fn is_missing_spawn_error(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::NotFound
}

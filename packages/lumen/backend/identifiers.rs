use super::*;

pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut chars = text.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        let mut out = collected;
        out.pop();
        out.push('…');
        out
    } else {
        collected
    }
}

pub fn is_blank_anchor(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    lower.is_empty()
        || matches!(
            lower.as_str(),
            "none" | "n/a" | "na" | "nil" | "null" | "-" | "无" | "暂无" | "没有"
        )
}

pub fn normalize_anchor_text(raw: &str) -> String {
    let trimmed = raw.trim().replace('\n', " ");
    let collapsed = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    if is_blank_anchor(&collapsed) {
        String::new()
    } else {
        collapsed
    }
}

pub fn strip_token_punctuation(raw: &str) -> &str {
    raw.trim_matches(|c: char| {
        matches!(
            c,
            '`' | '\''
                | '"'
                | '('
                | ')'
                | '['
                | ']'
                | '<'
                | '>'
                | '{'
                | '}'
                | ','
                | ';'
                | '.'
                | '!'
                | '?'
                | '，'
                | '。'
                | '；'
                | '：'
                | '、'
                | '）'
                | '（'
                | '】'
                | '【'
        )
    })
    .trim_end_matches(':')
}

pub fn sanitize_identifier(raw: &str) -> Option<String> {
    let stripped = strip_token_punctuation(raw).trim();
    if stripped.is_empty() || is_blank_anchor(stripped) {
        return None;
    }
    if stripped.chars().any(char::is_whitespace) {
        return None;
    }
    let normalized = if stripped.contains('\\') {
        stripped.replace('\\', "/")
    } else {
        stripped.to_string()
    };
    if normalized.chars().count() > MAX_IDENTIFIER_CHARS {
        return None;
    }
    if !normalized.chars().any(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(normalized)
}

pub fn push_unique_identifier(
    out: &mut Vec<String>,
    seen: &mut std::collections::HashSet<String>,
    raw: &str,
) {
    if out.len() >= MAX_ACTIVE_WORK_IDENTIFIERS {
        return;
    }
    if let Some(id) = sanitize_identifier(raw) {
        let key = id.to_ascii_lowercase();
        if seen.insert(key) {
            out.push(id);
        }
    }
}

pub fn is_valid_branch_token(raw: &str) -> bool {
    let s = strip_token_punctuation(raw);
    !s.is_empty()
        && s.len() <= MAX_IDENTIFIER_CHARS
        && s.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
}

pub fn is_hex_sha(s: &str, require_mixed: bool) -> bool {
    if !(7..=40).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    if !require_mixed {
        return true;
    }
    let has_digit = s.bytes().any(|b| b.is_ascii_digit());
    let has_alpha = s.bytes().any(|b| b.is_ascii_alphabetic());
    has_digit && has_alpha
}

pub fn is_build_timestamp(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 12 || !b.iter().all(u8::is_ascii_digit) {
        return false;
    }
    if !s.starts_with("20") {
        return false;
    }
    let month: u8 = s[4..6].parse().unwrap_or(0);
    let day: u8 = s[6..8].parse().unwrap_or(0);
    let hour: u8 = s[8..10].parse().unwrap_or(99);
    let min: u8 = s[10..12].parse().unwrap_or(99);
    (1..=12).contains(&month) && (1..=31).contains(&day) && hour <= 23 && min <= 59
}

pub fn is_semver_token(s: &str) -> bool {
    let body = s
        .strip_prefix('v')
        .or_else(|| s.strip_prefix('V'))
        .unwrap_or(s);
    let core = body.split('-').next().unwrap_or(body);
    let mut parts = core.split('.');
    let (Some(a), Some(b), Some(c), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    !a.is_empty()
        && !b.is_empty()
        && !c.is_empty()
        && a.bytes().all(|ch| ch.is_ascii_digit())
        && b.bytes().all(|ch| ch.is_ascii_digit())
        && c.bytes().all(|ch| ch.is_ascii_digit())
}

pub fn is_known_file_extension(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    const EXTS: &[&str] = &[
        ".rs", ".js", ".ts", ".tsx", ".jsx", ".mjs", ".cjs", ".json", ".toml", ".css", ".html",
        ".md", ".yml", ".yaml", ".sh", ".bat", ".cmd", ".ps1", ".py", ".go", ".sql", ".lock",
        ".svg", ".txt", ".xml", ".ini", ".cfg",
    ];
    EXTS.iter().any(|ext| lower.ends_with(ext))
}

pub fn is_likely_path_or_branch(s: &str) -> bool {
    if !s.is_ascii() || s.len() > MAX_IDENTIFIER_CHARS {
        return false;
    }
    if s.starts_with("http://")
        || s.starts_with("https://")
        || s.starts_with("file://")
        || s.starts_with("//")
    {
        return false;
    }
    if !s
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-' | b'+'))
    {
        return false;
    }
    if is_known_file_extension(s) {
        return s.bytes().any(|b| b.is_ascii_alphanumeric());
    }
    if !s.contains('/') || s.ends_with('/') {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    const PREFIXES: &[&str] = &[
        "feat/",
        "feature/",
        "fix/",
        "bugfix/",
        "chore/",
        "refactor/",
        "hotfix/",
        "release/",
        "codex/",
        "src/",
        "src-tauri/",
        "docs/",
        "tests/",
        "test/",
        "scripts/",
        "electron/",
        "server-go/",
        "assets/",
        "plugins/",
        "commands/",
        "./",
    ];
    PREFIXES.iter().any(|p| lower.starts_with(p))
}

pub fn extract_dirty_file_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let after_rename = trimmed
        .split_once(" -> ")
        .map(|(_, right)| right.trim())
        .unwrap_or(trimmed);
    let candidate = if let Some((prefix, rest)) = after_rename.split_once(char::is_whitespace) {
        if (1..=2).contains(&prefix.len())
            && prefix
                .bytes()
                .all(|b| matches!(b, b'M' | b'A' | b'D' | b'R' | b'C' | b'U' | b'?' | b'!'))
        {
            rest.trim()
        } else {
            after_rename
        }
    } else {
        after_rename
    };
    sanitize_identifier(candidate)
}

pub fn extract_commit_sha(line: &str) -> Option<String> {
    let first = strip_token_punctuation(line.split_whitespace().next()?);
    if is_hex_sha(first, false) {
        Some(first.to_ascii_lowercase())
    } else {
        None
    }
}

pub fn extract_leading_digits(raw: &str) -> Option<&str> {
    let s = raw.trim_start_matches('#');
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    if end > 0 {
        Some(&s[..end])
    } else {
        None
    }
}

pub fn extract_identifiers_from_text(
    text: &str,
    out: &mut Vec<String>,
    seen: &mut std::collections::HashSet<String>,
) {
    if text.trim().is_empty() || out.len() >= MAX_ACTIVE_WORK_IDENTIFIERS {
        return;
    }

    // 1. GitHub Actions CI run IDs inside URLs or paths (actions/runs/<digits>).
    let mut rest = text;
    while let Some(pos) = rest.find("actions/runs/") {
        let after = &rest[pos + "actions/runs/".len()..];
        if let Some(digits) = extract_leading_digits(after) {
            if digits.len() >= 6 {
                push_unique_identifier(out, seen, &format!("run:{digits}"));
            }
        }
        rest = after;
    }

    // 2. Token-by-token scan for labeled IDs and concrete hard-fact tokens.
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let mut i = 0;
    while i < tokens.len() && out.len() < MAX_ACTIVE_WORK_IDENTIFIERS {
        let raw_tok = tokens[i];
        let tok = strip_token_punctuation(raw_tok);
        let lower = tok.to_ascii_lowercase();

        // Labeled PR / Issue / Build / CI run / Branch / Commit.
        if matches!(lower.as_str(), "pr" | "pull") {
            if let Some(next) = tokens.get(i + 1) {
                let next_clean = strip_token_punctuation(next);
                if let Some(digits) = extract_leading_digits(next_clean) {
                    if (1..=7).contains(&digits.len())
                        && (next_clean.starts_with('#') || digits.len() == next_clean.len())
                    {
                        push_unique_identifier(out, seen, &format!("PR#{digits}"));
                        i += 2;
                        continue;
                    }
                }
            }
        }
        if let Some(num_part) = lower
            .strip_prefix("pr#")
            .or_else(|| lower.strip_prefix("pr:"))
        {
            if let Some(digits) = extract_leading_digits(num_part) {
                if (1..=7).contains(&digits.len()) && digits.len() == num_part.len() {
                    push_unique_identifier(out, seen, &format!("PR#{digits}"));
                    i += 1;
                    continue;
                }
            }
        }
        if lower == "issue" {
            if let Some(next) = tokens.get(i + 1) {
                let next_clean = strip_token_punctuation(next);
                if let Some(digits) = extract_leading_digits(next_clean) {
                    if (1..=7).contains(&digits.len())
                        && (next_clean.starts_with('#') || digits.len() == next_clean.len())
                    {
                        push_unique_identifier(out, seen, &format!("issue#{digits}"));
                        i += 2;
                        continue;
                    }
                }
            }
        }
        if let Some(num_part) = lower
            .strip_prefix("issue#")
            .or_else(|| lower.strip_prefix("issue:"))
        {
            if let Some(digits) = extract_leading_digits(num_part) {
                if (1..=7).contains(&digits.len()) && digits.len() == num_part.len() {
                    push_unique_identifier(out, seen, &format!("issue#{digits}"));
                    i += 1;
                    continue;
                }
            }
        }
        if matches!(lower.as_str(), "run" | "run_id" | "run-id") {
            if let Some(next) = tokens.get(i + 1) {
                let next_clean = strip_token_punctuation(next);
                if let Some(digits) = extract_leading_digits(next_clean) {
                    if digits.len() >= 6 && digits.len() == next_clean.len() {
                        push_unique_identifier(out, seen, &format!("run:{digits}"));
                        i += 2;
                        continue;
                    }
                }
            }
        }
        if let Some(num_part) = lower
            .strip_prefix("run:")
            .or_else(|| lower.strip_prefix("run_id:"))
            .or_else(|| lower.strip_prefix("run="))
        {
            if let Some(digits) = extract_leading_digits(num_part) {
                if digits.len() >= 6 && digits.len() == num_part.len() {
                    push_unique_identifier(out, seen, &format!("run:{digits}"));
                    i += 1;
                    continue;
                }
            }
        }
        if lower == "build" {
            if let Some(next) = tokens.get(i + 1) {
                let next_clean = strip_token_punctuation(next);
                if is_build_timestamp(next_clean) {
                    push_unique_identifier(out, seen, next_clean);
                    i += 2;
                    continue;
                }
                if let Some(digits) = extract_leading_digits(next_clean) {
                    if digits.len() >= 4 && digits.len() == next_clean.len() {
                        push_unique_identifier(out, seen, &format!("build:{digits}"));
                        i += 2;
                        continue;
                    }
                }
            }
        }
        if let Some(num_part) = lower
            .strip_prefix("build:")
            .or_else(|| lower.strip_prefix("build#"))
        {
            if let Some(digits) = extract_leading_digits(num_part) {
                if digits.len() >= 4 && digits.len() == num_part.len() {
                    push_unique_identifier(out, seen, &format!("build:{digits}"));
                    i += 1;
                    continue;
                }
            }
        }
        if lower == "branch" {
            if let Some(next) = tokens.get(i + 1) {
                let next_clean = strip_token_punctuation(next);
                if is_valid_branch_token(next_clean) {
                    push_unique_identifier(out, seen, next_clean);
                    i += 2;
                    continue;
                }
            }
        }
        if let Some(br_part) = tok
            .strip_prefix("branch:")
            .or_else(|| tok.strip_prefix("Branch:"))
        {
            if is_valid_branch_token(br_part) {
                push_unique_identifier(out, seen, br_part);
                i += 1;
                continue;
            }
        }
        if matches!(lower.as_str(), "commit" | "committed" | "pushed" | "merged") {
            if let Some(next) = tokens.get(i + 1) {
                let next_clean = strip_token_punctuation(next);
                if is_hex_sha(next_clean, false) {
                    push_unique_identifier(out, seen, &next_clean.to_ascii_lowercase());
                    i += 2;
                    continue;
                }
            }
        }

        // Standalone concrete tokens (never prose).
        let normalized_tok = if tok.contains('\\') {
            tok.replace('\\', "/")
        } else {
            tok.to_string()
        };
        if is_build_timestamp(&normalized_tok) {
            push_unique_identifier(out, seen, &normalized_tok);
        } else if is_hex_sha(&normalized_tok, true) {
            push_unique_identifier(out, seen, &normalized_tok.to_ascii_lowercase());
        } else if let Some(digits) = normalized_tok.strip_prefix('#') {
            if (1..=7).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()) {
                push_unique_identifier(out, seen, &normalized_tok);
            }
        } else if is_semver_token(&normalized_tok) {
            push_unique_identifier(out, seen, &normalized_tok);
        } else if is_likely_path_or_branch(&normalized_tok) {
            push_unique_identifier(out, seen, &normalized_tok);
        }

        i += 1;
    }
}

pub fn collect_project_key_identifiers(state: &LumenState, extra_texts: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    // 1. Current git branch (highest priority anchor).
    let branch = state.project_status.branch.trim();
    if !branch.is_empty() && is_valid_branch_token(branch) {
        push_unique_identifier(&mut out, &mut seen, branch);
    }

    // 2. Identifiers referenced in active next_action / waiting_on and extra synthesis text.
    extract_identifiers_from_text(&state.active_work.next_action, &mut out, &mut seen);
    extract_identifiers_from_text(&state.active_work.waiting_on, &mut out, &mut seen);
    for text in extra_texts {
        extract_identifiers_from_text(text, &mut out, &mut seen);
    }

    // 3. Preserve previously recorded concrete identifiers (no prose sentences).
    for id in &state.active_work.key_identifiers {
        push_unique_identifier(&mut out, &mut seen, id);
    }

    // 4. Recent commit SHAs.
    for commit in state.project_status.recent_commits.iter().take(2) {
        if let Some(sha) = extract_commit_sha(commit) {
            push_unique_identifier(&mut out, &mut seen, &sha);
        }
    }

    // 5. Dirty files and recent trail files.
    for dirty in state.project_status.dirty_files.iter().take(6) {
        if let Some(path) = extract_dirty_file_path(dirty) {
            push_unique_identifier(&mut out, &mut seen, &path);
        }
    }
    for ev in state.work_trail.iter().take(6) {
        for f in &ev.files {
            push_unique_identifier(&mut out, &mut seen, f);
        }
    }

    // 6. Concrete IDs in summary, active requirements, and recent trail prose.
    extract_identifiers_from_text(&state.project_status.summary, &mut out, &mut seen);
    for req in state
        .user_requirements
        .iter()
        .filter(|r| r.status != "done")
        .take(8)
    {
        extract_identifiers_from_text(&req.title, &mut out, &mut seen);
        extract_identifiers_from_text(&req.detail, &mut out, &mut seen);
    }
    for ev in state.work_trail.iter().take(8) {
        extract_identifiers_from_text(&ev.title, &mut out, &mut seen);
        extract_identifiers_from_text(&ev.detail, &mut out, &mut seen);
    }

    out
}

pub fn collect_session_key_identifiers(
    state: &SessionLumenState,
    extra_texts: &[&str],
) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    // 1. Active next_action / waiting_on and extra synthesis text.
    extract_identifiers_from_text(&state.active_work.next_action, &mut out, &mut seen);
    extract_identifiers_from_text(&state.active_work.waiting_on, &mut out, &mut seen);
    for text in extra_texts {
        extract_identifiers_from_text(text, &mut out, &mut seen);
    }

    // 2. Preserve existing concrete identifiers (no prose sentences).
    for id in &state.active_work.key_identifiers {
        push_unique_identifier(&mut out, &mut seen, id);
    }

    // 3. Modified / tracked session files and recent trail files.
    for f in state.files.iter().take(6) {
        push_unique_identifier(&mut out, &mut seen, f);
    }
    for ev in state.trail.iter().take(6) {
        for f in &ev.files {
            push_unique_identifier(&mut out, &mut seen, f);
        }
    }

    // 4. Concrete IDs in goal, summary, active requirements, and trail prose.
    extract_identifiers_from_text(&state.goal, &mut out, &mut seen);
    extract_identifiers_from_text(&state.summary, &mut out, &mut seen);
    for req in state
        .requirements
        .iter()
        .filter(|r| r.status != "done")
        .take(8)
    {
        extract_identifiers_from_text(&req.title, &mut out, &mut seen);
        extract_identifiers_from_text(&req.detail, &mut out, &mut seen);
    }
    for ev in state.trail.iter().take(8) {
        extract_identifiers_from_text(&ev.title, &mut out, &mut seen);
        extract_identifiers_from_text(&ev.detail, &mut out, &mut seen);
    }

    out
}

pub fn merge_project_active_work(
    state: &mut LumenState,
    incoming_next: &str,
    incoming_waiting: &str,
    force: bool,
    extra_texts: &[&str],
) {
    let next_action = normalize_anchor_text(incoming_next);
    if !next_action.is_empty() && (state.active_work.next_action.trim().is_empty() || force) {
        state.active_work.next_action = next_action;
    }
    let waiting_on = normalize_anchor_text(incoming_waiting);
    if !waiting_on.is_empty() && (state.active_work.waiting_on.trim().is_empty() || force) {
        state.active_work.waiting_on = waiting_on;
    }
    state.active_work.key_identifiers = collect_project_key_identifiers(state, extra_texts);
}

pub fn merge_session_active_work(
    state: &mut SessionLumenState,
    incoming_next: &str,
    incoming_waiting: &str,
    force: bool,
    extra_texts: &[&str],
) {
    let next_action = normalize_anchor_text(incoming_next);
    if !next_action.is_empty() {
        state.active_work.next_action = next_action;
    }
    let waiting_on = normalize_anchor_text(incoming_waiting);
    if !waiting_on.is_empty() && (state.active_work.waiting_on.trim().is_empty() || force) {
        state.active_work.waiting_on = waiting_on;
    }
    state.active_work.key_identifiers = collect_session_key_identifiers(state, extra_texts);
}

use super::*;

pub fn run_git_with_timeout(cwd: &str, args: &[&str], timeout: Duration) -> Option<String> {
    if !Path::new(cwd).is_dir() {
        return None;
    }
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(cwd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }

    let mut child = cmd.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut limited = stdout.take(MAX_GIT_OUTPUT_BYTES as u64);
        let _ = limited.read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };

    let bytes = reader.join().unwrap_or_default();
    let status = status?;
    if !status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCommitInfo {
    pub full_hash: String,
    pub short_hash: String,
    pub at_ms: u64,
    pub author: String,
    pub subject: String,
}

pub fn parse_git_commit_log(raw: &str) -> Vec<GitCommitInfo> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for line in raw.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.trim().is_empty() {
            continue;
        }
        let mut parts = trimmed.split('\x1f');
        let Some(full_hash) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(short_hash) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let ts_secs: u64 = parts
            .next()
            .map(str::trim)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let author = parts.next().map(str::trim).unwrap_or("git");
        let subject = parts.next().map(str::trim).unwrap_or("");
        if !seen.insert(short_hash.to_ascii_lowercase()) {
            continue;
        }
        out.push(GitCommitInfo {
            full_hash: full_hash.to_string(),
            short_hash: short_hash.to_string(),
            at_ms: ts_secs.saturating_mul(1000),
            author: if author.is_empty() {
                "git".to_string()
            } else {
                author.to_string()
            },
            subject: if subject.is_empty() {
                short_hash.to_string()
            } else {
                subject.to_string()
            },
        });
    }
    out
}

pub fn commit_to_trail_event(c: &GitCommitInfo) -> WorkTrailEvent {
    WorkTrailEvent {
        id: format!("commit:{}", c.short_hash),
        kind: "commit".to_string(),
        actor: c.author.clone(),
        title: c.subject.clone(),
        detail: c.short_hash.clone(),
        files: Vec::new(),
        at_ms: c.at_ms,
    }
}

pub fn sort_and_cap_trail(trail: &mut Vec<WorkTrailEvent>, max_items: usize) {
    trail.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then_with(|| a.id.cmp(&b.id)));
    trail.truncate(max_items.clamp(10, 500));
}

pub fn sync_commit_trails(
    trail: &mut Vec<WorkTrailEvent>,
    commits: Vec<WorkTrailEvent>,
    max_items: usize,
) {
    let mut by_id: std::collections::HashMap<String, WorkTrailEvent> =
        std::collections::HashMap::with_capacity(trail.len() + commits.len());
    for ev in trail.drain(..) {
        by_id.insert(ev.id.clone(), ev);
    }
    for commit in commits {
        by_id.insert(commit.id.clone(), commit);
    }
    *trail = by_id.into_values().collect();
    sort_and_cap_trail(trail, max_items);
}

pub fn build_session_summary_trail_event(
    session_id: &str,
    agent: &str,
    session: &SessionLumenState,
) -> Option<WorkTrailEvent> {
    let sid = session_id.trim();
    if sid.is_empty() {
        return None;
    }
    let summary = session.summary.trim();
    let goal = session.goal.trim();
    let long_summary = summary.contains('\n') || summary.chars().count() > 80;
    let title = if !summary.is_empty() && !long_summary {
        summary.to_string()
    } else if !goal.is_empty() {
        truncate_chars(goal, 80)
    } else if !summary.is_empty() {
        let first_line = summary
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or(summary);
        truncate_chars(first_line.trim_start_matches('#').trim(), 60)
    } else {
        return None;
    };
    let detail = if !summary.is_empty() && !goal.is_empty() && goal != summary {
        goal.to_string()
    } else {
        String::new()
    };
    let actor = {
        let a = agent.trim();
        if !a.is_empty() {
            a.to_string()
        } else {
            session
                .trail
                .iter()
                .map(|t| t.actor.trim())
                .find(|a| !a.is_empty() && *a != "user")
                .unwrap_or("session")
                .to_string()
        }
    };
    Some(WorkTrailEvent {
        id: format!("session:{sid}"),
        kind: "session".to_string(),
        actor,
        title,
        detail,
        files: session.files.iter().take(MAX_TRAIL_FILES).cloned().collect(),
        at_ms: if session.updated_at_ms > 0 {
            session.updated_at_ms
        } else {
            now_ms()
        },
    })
}

pub fn upsert_session_summary_trail_unlocked(
    config_path: &Path,
    cwd: &str,
    session_id: &str,
    agent: &str,
    session: &SessionLumenState,
    max_items: usize,
) -> Result<Option<LumenState>, String> {
    let trimmed_cwd = cwd.trim();
    if trimmed_cwd.is_empty() {
        return Ok(None);
    }
    let Some(ev) = build_session_summary_trail_event(session_id, agent, session) else {
        return Ok(None);
    };
    let mut state = load_project_state_unlocked(config_path, trimmed_cwd);
    state.cwd = trimmed_cwd.to_string();
    let id = ev.id.clone();
    state.work_trail.retain(|item| item.id != id);
    let ts = ev.at_ms;
    state.work_trail.push(ev);
    sort_and_cap_trail(&mut state.work_trail, max_items);
    state.updated_at_ms = state.updated_at_ms.max(ts);
    save_project_state_unlocked(config_path, &state)?;
    Ok(Some(state))
}

pub fn upsert_session_summary_trail(
    config_path: &Path,
    cwd: &str,
    session_id: &str,
    agent: &str,
    session: &SessionLumenState,
    max_items: usize,
) -> Result<Option<LumenState>, String> {
    let _guard = io_lock(config_path)?;
    upsert_session_summary_trail_unlocked(config_path, cwd, session_id, agent, session, max_items)
}

pub fn collect_session_summary_trails(config_path: &Path, cwd: &str) -> Vec<WorkTrailEvent> {
    let norm_cwd = normalize_cwd(cwd);
    if norm_cwd.is_empty() {
        return Vec::new();
    }
    let Some(dir) = sessions_dir(config_path) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(session) = serde_json::from_slice::<SessionLumenState>(&bytes) else {
            continue;
        };
        if session.cwd.trim().is_empty() || normalize_cwd(&session.cwd) != norm_cwd {
            continue;
        }
        if let Some(ev) = build_session_summary_trail_event(&session.session_id, "", &session) {
            out.push(ev);
        }
    }
    out
}

pub fn stitch_project_work_trail(
    config_path: &Path,
    state: &LumenState,
    max_items: usize,
) -> Vec<WorkTrailEvent> {
    let mut by_id: std::collections::HashMap<String, WorkTrailEvent> =
        std::collections::HashMap::with_capacity(state.work_trail.len());
    for ev in &state.work_trail {
        by_id.insert(ev.id.clone(), ev.clone());
    }
    for sess_ev in collect_session_summary_trails(config_path, &state.cwd) {
        match by_id.get(&sess_ev.id) {
            Some(existing)
                if existing.at_ms > sess_ev.at_ms
                    || (existing.at_ms == sess_ev.at_ms
                        && existing.actor != "session"
                        && sess_ev.actor == "session") => {}
            _ => {
                by_id.insert(sess_ev.id.clone(), sess_ev);
            }
        }
    }
    let mut stitched: Vec<WorkTrailEvent> = by_id.into_values().collect();
    sort_and_cap_trail(&mut stitched, max_items);
    stitched
}

pub struct GitSnapshot {
    pub is_git: bool,
    pub branch: String,
    pub dirty_files: Vec<String>,
    pub recent_commits: Vec<String>,
    pub commit_trails: Vec<WorkTrailEvent>,
}

pub fn collect_git_snapshot(cwd: &str) -> GitSnapshot {
    let timeout = Duration::from_millis(GIT_TIMEOUT_MS);
    let branch = run_git_with_timeout(cwd, &["rev-parse", "--abbrev-ref", "HEAD"], timeout)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if branch.is_empty() {
        return GitSnapshot {
            is_git: false,
            branch: String::new(),
            dirty_files: Vec::new(),
            recent_commits: Vec::new(),
            commit_trails: Vec::new(),
        };
    }
    let dirty_files = run_git_with_timeout(cwd, &["status", "--short"], timeout)
        .map(|s| {
            s.lines()
                .map(str::trim_end)
                .filter(|line| !line.trim().is_empty())
                .take(MAX_DIRTY_FILES)
                .map(|line| line.trim_start().to_string())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let formatted_log = run_git_with_timeout(
        cwd,
        &[
            "log",
            "-n",
            "30",
            "--format=%H%x1f%h%x1f%ct%x1f%an%x1f%s",
        ],
        timeout,
    )
    .unwrap_or_default();
    let parsed_commits = parse_git_commit_log(&formatted_log);
    let commit_trails: Vec<WorkTrailEvent> = parsed_commits
        .iter()
        .take(MAX_COMMIT_TRAIL_ITEMS)
        .map(commit_to_trail_event)
        .collect();
    let recent_commits = if !parsed_commits.is_empty() {
        parsed_commits
            .iter()
            .take(MAX_RECENT_COMMITS)
            .map(|c| format!("{} {}", c.short_hash, c.subject))
            .collect()
    } else {
        run_git_with_timeout(cwd, &["log", "-n", "5", "--oneline"], timeout)
            .map(|s| {
                s.lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .take(MAX_RECENT_COMMITS)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    GitSnapshot {
        is_git: true,
        branch,
        dirty_files,
        recent_commits,
        commit_trails,
    }
}

/// Refresh git branch, dirty files, and recent commits for a project.
/// Gracefully records empty git fields when the path is not a git repository.
pub fn refresh_git_status(config_path: &Path, cwd: &str) -> Result<LumenState, String> {
    let trimmed = cwd.trim();
    if trimmed.is_empty() {
        return Err("项目路径不能为空".to_string());
    }
    let snapshot = collect_git_snapshot(trimmed);
    let now = now_ms();

    let _guard = io_lock(config_path)?;
    let mut state = load_project_state_unlocked(config_path, trimmed);
    state.cwd = trimmed.to_string();
    state.project_status.branch = snapshot.branch;
    state.project_status.dirty_files = snapshot.dirty_files;
    state.project_status.recent_commits = snapshot.recent_commits;
    if snapshot.is_git && !snapshot.commit_trails.is_empty() {
        sync_commit_trails(
            &mut state.work_trail,
            snapshot.commit_trails,
            DEFAULT_MAX_TRAIL_ITEMS,
        );
    }
    state.project_status.updated_at_ms = now;
    state.updated_at_ms = now;
    refresh_auto_summary(&mut state);
    save_project_state_unlocked(config_path, &state)?;
    Ok(state)
}

pub fn record_trail_event_capped(
    config_path: &Path,
    cwd: &str,
    kind: &str,
    actor: &str,
    title: &str,
    detail: &str,
    files: Vec<String>,
    max_items: usize,
) -> Result<LumenState, String> {
    let trimmed_cwd = cwd.trim();
    if trimmed_cwd.is_empty() {
        return Err("项目路径不能为空".to_string());
    }
    let trimmed_title = title.trim();
    if trimmed_title.is_empty() {
        return Err("工作轨迹标题不能为空".to_string());
    }
    let cap = max_items.clamp(10, 500);
    let now = now_ms();
    let event = WorkTrailEvent {
        id: next_id("trail"),
        kind: normalize_trail_kind(kind),
        actor: {
            let a = actor.trim();
            if a.is_empty() {
                "system".to_string()
            } else {
                a.to_string()
            }
        },
        title: trimmed_title.to_string(),
        detail: detail.trim().to_string(),
        files: sanitize_files(files),
        at_ms: now,
    };

    let _guard = io_lock(config_path)?;
    let mut state = load_project_state_unlocked(config_path, trimmed_cwd);
    state.cwd = trimmed_cwd.to_string();
    state.work_trail.insert(0, event);
    state.work_trail.truncate(cap);
    state.updated_at_ms = now;
    save_project_state_unlocked(config_path, &state)?;
    Ok(state)
}

/// Append a work trail event for a project (newest first, capped at 120 items).
pub fn record_trail_event(
    config_path: &Path,
    cwd: &str,
    kind: &str,
    actor: &str,
    title: &str,
    detail: &str,
    files: Vec<String>,
) -> Result<LumenState, String> {
    record_trail_event_capped(
        config_path,
        cwd,
        kind,
        actor,
        title,
        detail,
        files,
        DEFAULT_MAX_TRAIL_ITEMS,
    )
}


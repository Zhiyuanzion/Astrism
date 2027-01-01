//! Completed, structured edit evidence. Store fingerprints rather than a second
//! copy of the project's source. A filesystem notification never names an author.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Edit {
    pub path: String,
    pub agent: String,
    pub actual_model: Option<String>,
    pub requested_model: Option<String>,
    pub session_id: String,
    pub turn_id: Option<String>,
    pub tool_id: String,
    pub timestamp_ms: u64,
    pub hunks: Vec<String>,
    pub evidence: String,
}

fn digest(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

// Match unique changed runs plus adjacent context without fixed coordinates.
// Ambiguous matches remain unknown.
fn anchors(diff: &str) -> Vec<Vec<String>> {
    let mut hunks = Vec::new();
    let mut lines = Vec::new();
    let mut in_hunk = false;
    fn runs(lines: &[&str]) -> Vec<String> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < lines.len() {
            if !lines[i].starts_with(['+', '-']) {
                i += 1;
                continue;
            }
            let start = i;
            while i < lines.len() && lines[i].starts_with(['+', '-', '\\']) {
                i += 1;
            }
            // One context line on either side distinguishes repeated edits,
            // while unrelated edits before/after don't change coordinates.
            let before = start
                .checked_sub(1)
                .and_then(|n| lines.get(n))
                .filter(|line| line.starts_with(' '))
                .copied()
                .unwrap_or("");
            let after = lines
                .get(i)
                .filter(|line| line.starts_with(' '))
                .copied()
                .unwrap_or("");
            let material = format!("{before}\n{}\n{after}", lines[start..i].join("\n"));
            out.push(digest(material.as_bytes()));
        }
        out
    }
    for line in diff.lines() {
        if line.starts_with("@@ ") {
            if in_hunk {
                hunks.push(runs(&lines));
            }
            lines.clear();
            in_hunk = true;
        } else if in_hunk && line.starts_with([' ', '+', '-', '\\']) {
            lines.push(line);
        }
    }
    if in_hunk {
        hunks.push(runs(&lines));
    }
    hunks
}

pub(crate) fn fingerprints(diff: &str) -> Vec<String> {
    anchors(diff).into_iter().flatten().collect()
}

/// Given two snapshots belonging to the successful atomic write, ask Git for
/// its normal unified-diff anchors. Do not inspect an unrelated dirty worktree.
pub(crate) fn atomic_hunks(before: &Path, after: &Path) -> Vec<String> {
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let output = cmd
        .args([
            "diff",
            "--no-index",
            "--no-ext-diff",
            "--no-color",
            "--no-textconv",
            "--unified=3",
            "--",
        ])
        .arg(before)
        .arg(after)
        .output();
    match output {
        Ok(out) if out.status.code() == Some(1) => std::str::from_utf8(&out.stdout)
            .map(fingerprints)
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

pub(crate) fn text_hunks(before: &str, after: &str) -> Vec<String> {
    let snapshots = (|| -> std::io::Result<_> {
        let mut old = tempfile::NamedTempFile::new()?;
        let mut new = tempfile::NamedTempFile::new()?;
        old.write_all(before.as_bytes())?;
        new.write_all(after.as_bytes())?;
        Ok((old, new))
    })();
    snapshots
        .ok()
        .map(|(old, new)| atomic_hunks(old.path(), new.path()))
        .unwrap_or_default()
}

fn root(cwd: &Path) -> Option<PathBuf> {
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let output = cmd
        .current_dir(cwd)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok();
    let git_root = output
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|text| PathBuf::from(text.trim()));
    git_root.as_deref().unwrap_or(cwd).canonicalize().ok()
}

fn worktree_path(cwd: &Path, file: &Path) -> Option<(PathBuf, String)> {
    let canonical_cwd = cwd.canonicalize().ok()?;
    let root = root(cwd)?;
    let absolute = if file.is_absolute() {
        file.to_path_buf()
    } else {
        canonical_cwd.join(file)
    };
    let canonical = absolute.canonicalize().ok().or_else(|| {
        let parent = absolute.parent()?.canonicalize().ok()?;
        Some(parent.join(absolute.file_name()?))
    })?;
    let relative = canonical.strip_prefix(&root).ok()?;
    if relative
        .components()
        .any(|p| !matches!(p, std::path::Component::Normal(_)))
    {
        return None;
    }
    Some((root, relative.to_str()?.replace('\\', "/")))
}

fn project_directory(config: &Path, root: &Path) -> Option<PathBuf> {
    Some(
        config
            .parent()?
            .join("trail")
            .join(digest(root.to_string_lossy().as_bytes())),
    )
}

fn directory(config: &Path, root: &Path, path: &str) -> Option<PathBuf> {
    Some(project_directory(config, root)?.join(digest(path.as_bytes())))
}

fn read_events(dir: &Path) -> impl Iterator<Item = Edit> {
    fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            if entry.path().extension()?.to_str()? != "json" {
                return None;
            }
            serde_json::from_slice(&fs::read(entry.path()).ok()?).ok()
        })
}

pub(crate) fn project_events(config: &Path, cwd: &Path, session: Option<&str>) -> Vec<Edit> {
    let Some(root) = root(cwd) else {
        return Vec::new();
    };
    let Some(dir) = project_directory(config, &root) else {
        return Vec::new();
    };
    let canonical = cwd.canonicalize().unwrap_or_else(|_| root.clone());
    let prefix = canonical
        .strip_prefix(&root)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    let mut events = Vec::new();
    for dir in fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
    {
        events.extend(read_events(&dir.path()).filter(|event| {
            session.is_none_or(|sid| event.session_id == sid)
                && (prefix.is_empty() || event.path.starts_with(&format!("{prefix}/")))
        }));
    }
    events.sort_by_key(|event| std::cmp::Reverse(event.timestamp_ms));
    events
}

pub(crate) fn record(
    config: &Path,
    cwd: &str,
    path: &str,
    agent: &str,
    actual: Option<String>,
    requested: Option<String>,
    session: &str,
    turn: Option<String>,
    tool: &str,
    hunks: Vec<String>,
    evidence: &str,
) -> Option<Value> {
    let (root, relative) = worktree_path(Path::new(cwd), Path::new(path))?;
    let event = Edit {
        path: relative.clone(),
        agent: agent.into(),
        actual_model: actual,
        requested_model: requested,
        session_id: session.into(),
        turn_id: turn,
        tool_id: tool.into(),
        timestamp_ms: crate::now_ms(),
        hunks,
        evidence: evidence.into(),
    };
    // A file per structured call avoids interleaving writes from desktop and
    // Aureole Core; idempotent external completion events share the same key.
    let result = (|| -> Option<Value> {
        let dir = directory(config, &root, &relative)?;
        fs::create_dir_all(&dir).ok()?;
        let key = digest(&serde_json::to_vec(&(session, event.turn_id.as_deref(), tool)).ok()?);
        let target = dir.join(format!("{key}.json"));
        let mut temp = tempfile::NamedTempFile::new_in(&dir).ok()?;
        temp.write_all(&serde_json::to_vec(&event).ok()?).ok()?;
        match temp.persist_noclobber(&target) {
            Ok(_) => serde_json::to_value(event).ok(),
            Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => {
                // A duplicate completion is the already persisted event.
                serde_json::from_slice::<Value>(&fs::read(target).ok()?).ok()
            }
            Err(_) => None,
        }
    })();
    if result.is_none() {
        eprintln!("Trail: could not store edit attribution");
    }
    result
}

pub(crate) fn review(config: &Path, cwd: &Path, path: &str, diff: &str) -> Value {
    let events: Vec<Edit> = worktree_path(cwd, Path::new(path))
        .and_then(|(root, path)| directory(config, &root, &path))
        .map(|dir| read_events(&dir).collect())
        .unwrap_or_default();
    let anchors = anchors(diff);
    let mut counts = std::collections::HashMap::new();
    for hash in anchors.iter().flatten() {
        *counts.entry(hash.clone()).or_insert(0usize) += 1;
    }
    let hunks: Vec<Value> = anchors.into_iter().enumerate().map(|(index, hashes)| {
        let mut sources = Vec::<&Edit>::new();
        let mut known = 0;
        for hash in &hashes {
            if counts.get(hash) != Some(&1) { continue; }
            let mut matches = events.iter().filter(|e| e.hunks.contains(hash));
            let Some(event) = matches.next() else { continue };
            if matches.next().is_some() || event.hunks.iter().filter(|h| *h == hash).count() != 1 { continue; }
            known += 1;
            if !sources.iter().any(|prior|std::ptr::eq(*prior,event)) { sources.push(event); }
        }
        // This is historical content equality, not edit continuity. Another user may have
        // reverted the edit and later produced the exact same diff.
        json!({"hunk_index":index,"historical_matches":sources,"matched_changes":known,"total_changes":hashes.len()})
    }).collect();
    json!(hunks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shifted_and_merged_hunks_match_only_unique_evidence() {
        let first = "@@ -1,3 +1,3 @@\n start\n-old\n+new\n middle\n";
        let second = "@@ -30,3 +30,3 @@\n middle\n-before\n+after\n end\n";
        let merged = "@@ -21,5 +21,5 @@\n start\n-old\n+new\n middle\n-before\n+after\n end\n";
        let temp = tempfile::tempdir().unwrap();
        let cwd = temp.path().join("project");
        fs::create_dir(&cwd).unwrap();
        let file = cwd.join("a.rs");
        fs::write(&file, "new").unwrap();
        let config = temp.path().join("config.json");
        let path = file.to_str().unwrap();
        let root = cwd.to_str().unwrap();
        assert!(record(
            &config,
            root,
            path,
            "native",
            Some("actual-a".into()),
            Some("alias".into()),
            "one",
            Some("turn".into()),
            "tool-a",
            fingerprints(first),
            "atomic_write"
        )
        .is_some());
        assert!(record(
            &config,
            root,
            path,
            "codex",
            None,
            Some("requested-b".into()),
            "two",
            Some("turn".into()),
            "tool-b",
            fingerprints(second),
            "structured_file_change"
        )
        .is_some());
        let result = review(&config, &cwd, "a.rs", merged);
        assert_eq!(result[0]["matched_changes"], 2);
        assert_eq!(result[0]["total_changes"], 2);
        assert!(result[0]["source"].is_null());
        assert_eq!(
            result[0]["historical_matches"][0]["actual_model"],
            "actual-a"
        );
        assert!(result[0]["historical_matches"][1]["actual_model"].is_null());
        assert_eq!(
            result[0]["historical_matches"][1]["requested_model"],
            "requested-b"
        );
        assert!(record(
            &config,
            root,
            path,
            "native",
            Some("actual-c".into()),
            None,
            "three",
            Some("turn".into()),
            "tool-c",
            fingerprints(first),
            "atomic_write"
        )
        .is_some());
        assert_eq!(
            review(&config, &cwd, "a.rs", merged)[0]["matched_changes"],
            1
        );
    }
}

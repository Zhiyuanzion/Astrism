//! Resolve a pane's own transcript. A cwd, title, timestamp or recently
//! modified file does not prove which of several agents owns that pane.
use super::*;

fn native_id<'a>(agent: &str, term: &'a Value) -> Option<&'a str> {
    let address = term["address"].as_str()?;
    if address.is_empty() || address.contains('/') {
        // A peer's working directory is not a local history namespace.
        return None;
    }
    let labelled = term["labels"]["agent_session_id"].as_str();
    if term["labels"]["agent"]
        .as_str()
        .is_some_and(|a| super::super::agents::normalize_agent_key(a) != agent)
    {
        return None;
    }
    let args = &term["argv"];
    let executable = args[0]
        .as_str()
        .map(super::super::herdr::terminal_program_stem);
    if executable.is_some_and(|cmd| !cmd.eq_ignore_ascii_case(agent)) {
        return None;
    }
    let resumed = if executable.is_some() {
        transcript_spec(agent).and_then(|spec|spec.manifest["agent"]["transcript"]["resumeFlags"]
            .as_array().and_then(|flags|flags.iter().any(|v|v.as_str()==args[1].as_str()).then_some(())))
            .and_then(|_|args[2].as_str())
    } else {
        None
    };
    if labelled.is_some() && resumed.is_some() && labelled != resumed {
        return None;
    }
    let id = labelled.or(resumed)?;
    (!id.is_empty()
        && !id.starts_with("hub-")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        && !id.starts_with('-'))
    .then_some(id)
}

fn matches_session(agent: &str, cwd: &str, session: &str, entry: &SessionTarget) -> bool {
    if entry.agent != agent || entry.session_id != session || cwd.trim().is_empty() || cwd == "-" {
        return false;
    }
    #[cfg(windows)]
    {
        entry
            .cwd
            .replace('\\', "/")
            .eq_ignore_ascii_case(&cwd.replace('\\', "/"))
    }
    #[cfg(not(windows))]
    {
        entry.cwd == cwd
    }
}

fn reported_activity(term: &Value) -> Option<&'static str> {
    let state = term["status"]["state"].as_str().or_else(|| {
        term["records"]
            .as_object()?
            .values()
            .any(|record| record["state"] == "blocked")
            .then_some("blocked")
    });
    match state? {
        "blocked" => Some("needs_input"),
        "working" => Some("working"),
        "done" => Some("done"),
        "idle" => Some("idle"),
        "error" => Some("error"),
        _ => None,
    }
}

pub(in crate::commands) fn load_detail(
    agent: &str,
    term: &Value,
    title: &str,
) -> Option<PaneTranscript> {
    let id = native_id(agent, term)?;
    let cwd = term["cwd"].as_str()?;
    let (mut transcript, _) = load_chat_session_history(
        agent,
        cwd,
        Some(id),
        term["created_ms"].as_u64()?,
        Some(MAX_TURNS),
        None,
    )?;
    let entry = session_target(&transcript.path)?;
    if !matches_session(agent, cwd, id, &entry) || transcript.session_id.as_deref() != Some(id) {
        return None;
    }
    if let Some(activity) = reported_activity(term) {
        transcript.activity = activity.into();
    }
    transcript.detail.title = title.to_owned();
    Some(transcript)
}

/// Poll native status before considering the explicitly bound local history.
/// Never rescan the filesystem for every pane on the background polling path.
pub(in crate::commands) fn load_activity(
    agent: &str,
    term: &Value,
) -> Option<(String, Option<String>)> {
    let id = native_id(agent, term);
    if let Some(activity) = reported_activity(term) {
        return Some((activity.into(), id.map(str::to_owned)));
    }
    let id = id?;
    let cwd = term["cwd"].as_str()?;
    let entries = cached_history_sessions(
        |row| row.agent == agent && row.session_id == id && row.cwd == cwd,
        2,
    );
    let [entry] = entries.as_slice() else {
        return None;
    };
    let path = Path::new(&entry.path);
    let target = session_target(path)?;
    if !matches_session(agent, cwd, id, &target) {
        return None;
    }
    let spec=transcript_spec(&format_for_owner(agent))?;
    let mut parsed:Parsed=call(&spec,"tailParse",serde_json::json!({"path":path,"maxBytes":MAX_ACTIVITY_BYTES}))?;
    strip_injected_context_from_turns(&mut parsed.turns);
    if parsed.turns.is_empty()
        || parsed
            .session_id
            .as_deref()
            .is_some_and(|found| found != id)
    {
        return None;
    }
    Some((activity_of(&parsed.turns, None), Some(id.to_owned())))
}

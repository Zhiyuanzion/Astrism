pub fn build_cross_agent_brief(digest: &SourceDigest) -> String {
    let mut lines = Vec::new();
    for sig in digest.agent_signals.iter().take(6) {
        let cwd = if sig.latest_cwd.trim().is_empty() {
            String::new()
        } else {
            format!(" ({})", sig.latest_cwd.trim())
        };
        let detail = if !sig.excerpt.trim().is_empty() {
            sig.excerpt.trim().replace('\n', " ")
        } else {
            sig.latest_title.trim().replace('\n', " ")
        };
        if !detail.is_empty() {
            lines.push(format!(
                "- [{}]{cwd}：{}",
                sig.agent,
                truncate_chars(&detail, 130)
            ));
        }
    }
    if let Some((role, text, _)) = digest.nexus_msgs.last() {
        lines.push(format!(
            "- [stella/{role}]：{}",
            truncate_chars(&text.replace('\n', " "), 120)
        ));
    }
    lines.join("\n")
}

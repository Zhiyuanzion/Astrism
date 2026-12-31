use super::*;

pub fn local_time_zone_offset() -> String {
    Local::now().offset().to_string()
}

pub fn normalize_optional_field(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub fn parse_fixed_offset(raw: &str) -> Option<FixedOffset> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("z") || trimmed.eq_ignore_ascii_case("utc") {
        return FixedOffset::east_opt(0);
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() == 6 && (bytes[0] == b'+' || bytes[0] == b'-') && bytes[3] == b':' {
        let sign = if bytes[0] == b'-' { -1 } else { 1 };
        let hours: i32 = std::str::from_utf8(&bytes[1..3]).ok()?.parse().ok()?;
        let mins: i32 = std::str::from_utf8(&bytes[4..6]).ok()?.parse().ok()?;
        if hours <= 23 && mins <= 59 {
            return FixedOffset::east_opt(sign * (hours * 3600 + mins * 60));
        }
    }
    None
}

pub fn format_ts_with_tz(ts_ms: u64, tz: Option<&str>) -> Option<String> {
    if ts_ms == 0 {
        return None;
    }
    let dt = DateTime::from_timestamp_millis(ts_ms as i64)?;
    let offset = tz
        .and_then(parse_fixed_offset)
        .unwrap_or_else(|| *Local::now().offset());
    let local = dt.with_timezone(&offset);
    Some(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{}",
        local.year(),
        local.month(),
        local.day(),
        local.hour(),
        local.minute(),
        local.second(),
        offset
    ))
}

pub fn parse_sent_at_ms(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return u64::try_from(dt.timestamp_millis()).ok();
    }
    None
}

pub fn compare_time_anchor(a: &str, b: &str) -> std::cmp::Ordering {
    match (parse_sent_at_ms(a), parse_sent_at_ms(b)) {
        (Some(ta), Some(tb)) => ta.cmp(&tb).then_with(|| a.cmp(b)),
        _ => a.cmp(b),
    }
}

pub fn sent_at_bounds<'a>(items: impl IntoIterator<Item = &'a MirageMemoryItem>) -> (Option<String>, Option<String>) {
    let mut earliest: Option<String> = None;
    let mut latest: Option<String> = None;
    for item in items {
        for cand in [
            item.sent_at.as_deref(),
            item.earliest_sent_at.as_deref(),
            item.latest_sent_at.as_deref(),
        ]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        {
            if earliest
                .as_deref()
                .is_none_or(|cur| compare_time_anchor(cand, cur).is_lt())
            {
                earliest = Some(cand.to_string());
            }
            if latest
                .as_deref()
                .is_none_or(|cur| compare_time_anchor(cand, cur).is_gt())
            {
                latest = Some(cand.to_string());
            }
        }
    }
    (earliest, latest)
}

pub fn format_prompt_time_hint(item: &MirageMemoryItem) -> String {
    let mut parts = Vec::new();
    if let Some(sent_at) = item.sent_at.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let tz = item
            .time_zone
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let sent_display = match tz {
            Some(tz_str) if !sent_at.ends_with(tz_str) => format!("{sent_at} {tz_str}"),
            _ => sent_at.to_string(),
        };
        parts.push(format!("事件:{sent_display}"));
    }
    if item.created_at_ms > 0 {
        if let Some(saved) = format_ts_with_tz(item.created_at_ms, item.time_zone.as_deref()) {
            let short = saved.get(..10).unwrap_or(saved.as_str());
            parts.push(format!("保存:{short}"));
        }
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("({}) ", parts.join("; "))
    }
}

pub fn normalize_scope(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || matches!(trimmed.as_str(), "global" | "unified" | "all" | "统一") {
        "global".to_string()
    } else {
        canonical_target_key(&trimmed)
    }
}

pub const CONTEXT_START: &str = "<astrism_context source=\"turn\">\n";

pub const PLAIN_CONTEXT_START: &str = "<astrism_context>\n";

pub const CONTEXT_END: &str = "\n</astrism_context>";

pub fn strip_injected_memory_blocks(text: &str) -> String {
    let mut rest = text.trim_start();
    loop {
        let body = rest
            .strip_prefix(CONTEXT_START)
            .or_else(|| rest.strip_prefix(PLAIN_CONTEXT_START));
        if let Some(body) = body {
            if let Some((_, prompt)) = body.split_once(CONTEXT_END) {
                rest = prompt.trim_start();
                continue;
            }
            return text.to_owned();
        }
        break;
    }
    // Older clients emitted consecutive tagged prefixes without an envelope.
    // Never scan inside the user's request or discard an unterminated example.
    for (open, close) in [
        ("<lumen_state cwd=\"", "</lumen_state>"),
        ("<rolllog_dreaming_memory target=\"", "</rolllog_dreaming_memory>"),
        ("<mirage_memory target=\"", "</mirage_memory>"),
    ] {
        if let Some(body) = rest.strip_prefix(open) {
            if let Some((_, tail)) = body.split_once(close) {
                if tail.is_empty() || tail.starts_with('\n') || tail.starts_with("\r\n")
                    || tail.starts_with("<mirage_memory target=\"")
                {
                    rest = tail.trim_start();
                }
            }
        }
    }
    rest.trim_end().to_owned()
}

pub fn normalize_category(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "profile" | "画像" | "用户画像" => "profile",
        "preference" | "偏好" | "习惯" | "风格" => "preference",
        "constraint" | "约束" | "规则" | "禁忌" => "constraint",
        "project" | "项目" | "架构" | "任务" => "project",
        "timeline" | "时间线" | "进展" | "计划" | "日程" => "timeline",
        _ => "fact",
    }
    .to_string()
}

pub fn normalize_temporal(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "planned" | "计划" | "计划中" => "planned",
        "completed" | "done" | "已完成" => "completed",
        "expired" | "stale" | "已过期" => "expired",
        _ => "active",
    }
    .to_string()
}

pub fn category_rank(cat: &str) -> u8 {
    match cat {
        "constraint" => 0,
        "preference" => 1,
        "project" => 2,
        "profile" => 3,
        "timeline" => 4,
        _ => 5,
    }
}

pub fn category_label(cat: &str) -> &'static str {
    match cat {
        "profile" => "画像",
        "preference" => "偏好",
        "constraint" => "约束",
        "project" => "项目",
        "timeline" => "时间线",
        _ => "事实",
    }
}


#[derive(Deserialize)]
pub struct LlmSynthesisOutput {
    #[serde(default)]
    pub summary_md: String,
    #[serde(default)]
    pub cross_agent_brief: String,
    #[serde(default)]
    pub items: Vec<LlmSynthesisItem>,
    #[serde(default)]
    pub conflicts_resolved: usize,
    #[serde(default)]
    pub note: String,
}

#[derive(Deserialize)]
pub struct LlmSynthesisItem {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub temporal_state: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub pinned: bool,
    #[serde(default)]
    pub confidence: Option<u8>,
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default, alias = "sentAt")]
    pub sent_at: Option<String>,
    #[serde(default, alias = "timeZone")]
    pub time_zone: Option<String>,
}

pub fn extract_json_object(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        return Some(trimmed.to_string());
    }
    if let Some(start) = trimmed.find("```") {
        let rest = &trimmed[start + 3..];
        let body = rest.split_once('\n').map(|(_, b)| b).unwrap_or(rest);
        if let Some(end) = body.find("```") {
            let candidate = body[..end].trim();
            if candidate.starts_with('{') && candidate.ends_with('}') {
                return Some(candidate.to_string());
            }
        }
    }
    let first = trimmed.find('{')?;
    let last = trimmed.rfind('}')?;
    if last > first {
        Some(trimmed[first..=last].to_string())
    } else {
        None
    }
}

pub fn sanitize_extraction_error_with_secret(raw: &str, secret: &str) -> String {
    static URL_QUERY_RE: OnceLock<Regex> = OnceLock::new();
    static BEARER_RE: OnceLock<Regex> = OnceLock::new();
    static KEY_PREFIX_RE: OnceLock<Regex> = OnceLock::new();
    static KV_SECRET_RE: OnceLock<Regex> = OnceLock::new();

    let url_query_re = URL_QUERY_RE.get_or_init(|| {
        Regex::new(r#"(https?://[^\s"'?#]+)\?[^\s"'#]*"#).expect("valid url regex")
    });
    let bearer_re = BEARER_RE
        .get_or_init(|| Regex::new(r#"(?i)\b(bearer\s+)[^\s"',;]+"#).expect("valid bearer regex"));
    let key_prefix_re = KEY_PREFIX_RE.get_or_init(|| {
        Regex::new(r"\b(?:sk-[A-Za-z0-9_-]{8,}|AIza[0-9A-Za-z_-]{10,}|gh[pousr]_[A-Za-z0-9]{10,}|xox[baprs]-[A-Za-z0-9-]{10,})\b")
            .expect("valid key prefix regex")
    });
    let kv_secret_re = KV_SECRET_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)\b(api[_-]?key|access[_-]?token|refresh[_-]?token|auth[_-]?token|token|secret|password)\s*[:=]\s*([^\s"',;&}]+)"#,
        )
        .expect("valid kv secret regex")
    });

    let mut text = raw.to_string();
    let trimmed_secret = secret.trim();
    if trimmed_secret.len() >= 8 && trimmed_secret != "magpie" {
        text = text.replace(trimmed_secret, "[REDACTED]");
    }
    text = url_query_re.replace_all(&text, "$1").into_owned();
    text = bearer_re.replace_all(&text, "${1}[REDACTED]").into_owned();
    text = key_prefix_re.replace_all(&text, "[REDACTED]").into_owned();
    text = kv_secret_re
        .replace_all(&text, "${1}=[REDACTED]")
        .into_owned();

    let single_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single_line.chars();
    let truncated: String = chars.by_ref().take(EXTRACTION_ERROR_MAX_CHARS).collect();
    if chars.next().is_some() {
        format!("{}…", truncated.trim_end())
    } else {
        truncated
    }
}

pub struct LlmSynthesisOutcome {
    pub output: Option<LlmSynthesisOutput>,
    pub model_used: String,
    pub primary_model: String,
    pub fallback_model: String,
    pub error: Option<String>,
    pub attempted: bool,
}

impl LlmSynthesisOutcome {
    pub fn skipped() -> Self {
        Self {
            output: None,
            model_used: String::new(),
            primary_model: String::new(),
            fallback_model: String::new(),
            error: None,
            attempted: false,
        }
    }

    pub fn should_advance_watermark(&self) -> bool {
        !self.attempted || self.output.is_some()
    }
}

pub async fn run_llm_with_fallback<F, Fut>(
    primary_model: &str,
    brain_model: &str,
    secret: &str,
    mut run: F,
) -> LlmSynthesisOutcome
where
    F: FnMut(String) -> Fut,
    Fut: std::future::Future<Output = Result<LlmSynthesisOutput, String>>,
{
    let primary = primary_model.trim();
    if primary.is_empty() {
        return LlmSynthesisOutcome::skipped();
    }
    match run(primary.to_string()).await {
        Ok(output) => LlmSynthesisOutcome {
            output: Some(output),
            model_used: primary.to_string(),
            primary_model: primary.to_string(),
            fallback_model: String::new(),
            error: None,
            attempted: true,
        },
        Err(err) => {
            let primary_err = sanitize_extraction_error_with_secret(&err, secret);
            let brain = brain_model.trim();
            if !brain.is_empty() && brain != primary {
                match run(brain.to_string()).await {
                    Ok(output) => LlmSynthesisOutcome {
                        output: Some(output),
                        model_used: brain.to_string(),
                        primary_model: primary.to_string(),
                        fallback_model: brain.to_string(),
                        error: Some(primary_err),
                        attempted: true,
                    },
                    Err(fb_err) => {
                        let fb_clean = sanitize_extraction_error_with_secret(&fb_err, secret);
                        let combined = sanitize_extraction_error_with_secret(
                            &format!("{primary_err}；回退 {brain} 失败: {fb_clean}"),
                            secret,
                        );
                        LlmSynthesisOutcome {
                            output: None,
                            model_used: String::new(),
                            primary_model: primary.to_string(),
                            fallback_model: brain.to_string(),
                            error: Some(combined),
                            attempted: true,
                        }
                    }
                }
            } else {
                LlmSynthesisOutcome {
                    output: None,
                    model_used: String::new(),
                    primary_model: primary.to_string(),
                    fallback_model: String::new(),
                    error: Some(primary_err),
                    attempted: true,
                }
            }
        }
    }
}

pub fn apply_extraction_health(
    health: &mut MirageExtractionHealth,
    outcome: &LlmSynthesisOutcome,
    finished_at_ms: u64,
) {
    if !outcome.attempted {
        return;
    }
    if outcome.output.is_some() && outcome.error.is_none() {
        health.model = outcome.primary_model.clone();
        health.fallback_model.clear();
        health.last_error.clear();
        health.consecutive_failures = 0;
        health.last_succeeded_at_ms = finished_at_ms;
        return;
    }
    if let Some(err) = &outcome.error {
        if health.model != outcome.primary_model {
            health.consecutive_failures = 0;
        }
        health.model = outcome.primary_model.clone();
        health.fallback_model = outcome.fallback_model.clone();
        health.last_error = err.clone();
        health.consecutive_failures = health.consecutive_failures.saturating_add(1);
        health.last_failed_at_ms = finished_at_ms;
        if outcome.output.is_some() {
            health.last_succeeded_at_ms = finished_at_ms;
        }
    }
}

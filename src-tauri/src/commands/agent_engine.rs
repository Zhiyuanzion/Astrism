//! Unified Agent Invocation Engine & Turn Trace Inspector.
//!
//! All agent calls across Astrism (main chat, Galaxia rooms, Galaxia dispersion/handoff,
//! missions, and Stella) report into this module so context injection, permission_mode
//! overrides, transport selection, and fallback reasons stay consistent and observable.

use crate::commands::herdr::{self, AgentChatSession, AgentTurnResult, TurnLimit};
use crate::models::{now_ms, AppState};
use crate::plugins::agents::AgentPluginConfig;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value, Map};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use tauri::{AppHandle, Emitter, Manager};

mod history;

const MAX_TRACES: usize = 80;
const TRACE_EVENT: &str = "hub-agent-trace-updated";

static TRACE_SEQ: AtomicU64 = AtomicU64::new(1);
static TRACE_APP: LazyLock<Mutex<Option<AppHandle>>> = LazyLock::new(|| Mutex::new(None));
static TURN_TRACES: LazyLock<Mutex<VecDeque<TurnTrace>>> =
    LazyLock::new(|| Mutex::new(VecDeque::with_capacity(MAX_TRACES)));

static HISTORY: Mutex<Option<PathBuf>> = Mutex::new(None);

// Only operational metadata crosses restarts. Never persist prompt, tool
// arguments/results, paths, session IDs, error text or stage previews.
fn summary(t: &TurnTrace) -> TurnTrace {
    TurnTrace {
        archived: true,
        id: t.id.clone(),
        caller: t.caller.clone(),
        agent: t.agent.clone(),
        canonical_agent: t.canonical_agent.clone(),
        transport: t.transport.clone(),
        permission_mode: t.permission_mode.clone(),
        prompt_chars: t.prompt_chars,
        injected_chars: t.injected_chars,
        reply_chars: t.reply_chars,
        status: t.status.clone(),
        started_at_ms: t.started_at_ms,
        finished_at_ms: t.finished_at_ms,
        duration_ms: t.duration_ms,
        external_usage: t.external_usage.clone(),
        stages: t
            .stages
            .iter()
            .map(|st| TraceStage {
                component: st.component.clone(),
                action: if st.component.starts_with("Stella Tool ·") {
                    String::new()
                } else {
                    st.action.clone()
                },
                status: st.status.clone(),
                chars: st.chars,
                at_ms: st.at_ms,
                detail: String::new(),
                preview: None,
            })
            .collect(),
        requests: t.requests.iter().map(|r| ModelRequestTrace {
            provider: r.provider.clone(), model: r.model.clone(), started_at_ms: r.started_at_ms,
            context_window: r.context_window, input_tokens: r.input_tokens, cached_tokens: r.cached_tokens,
            output_tokens: r.output_tokens, duration_ms: r.duration_ms, ttft_ms: r.ttft_ms,
            retried: r.retried, status: r.status.clone(), masked_values: r.masked_values, masking_ms: r.masking_ms, request: None, response: None
        }).collect(),
        ..Default::default()
    }
}

fn save_history() -> Result<(), String> {
    let history = HISTORY.lock().map_err(|e| e.to_string())?;
    let Some(path) = history.as_ref() else {
        return Ok(());
    };
    let rows: Vec<_> = TURN_TRACES
        .lock()
        .map_err(|e| e.to_string())?
        .iter()
        .filter(|t| t.finished_at_ms.is_some())
        .map(summary)
        .collect();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let data = serde_json::to_vec(&rows).map_err(|e| e.to_string())?;
    super::write_atomic(path, &data).map_err(|e| e.to_string())
}

pub(crate) fn set_app_handle(app: AppHandle) {
    if let Ok(dir) = app.path().app_config_dir() {
        let path = dir.join("agent-trace-summary.json");
        if let Some(rows) = std::fs::read(&path)
            .ok()
            .and_then(|data| serde_json::from_slice::<Vec<TurnTrace>>(&data).ok())
        {
            if let Ok(mut traces) = TURN_TRACES.lock() {
                traces.extend(rows.iter().take(MAX_TRACES).map(summary));
            }
        }
        if let Ok(mut history) = HISTORY.lock() {
            *history = Some(path);
        }
    }
    if let Ok(mut guard) = TRACE_APP.lock() {
        *guard = Some(app);
    }
}

fn emit_trace_update(trace_id: &str) {
    let app = TRACE_APP.lock().ok().and_then(|g| g.clone());
    if let Some(app) = app {
        let _ = app.emit(TRACE_EVENT, serde_json::json!({ "id": trace_id }));
    }
}

fn truncate_preview(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    match trimmed.char_indices().nth(max_chars) {
        Some((idx, _)) => format!("{}…", &trimmed[..idx]),
        None => trimmed.to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceStage {
    pub component: String,
    pub action: String,
    /// One of: "injected" | "active" | "skipped" | "dedup" | "fallback" | "error"
    pub status: String,
    pub chars: usize,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    pub at_ms: u64,
}

/// Live model request detail; bodies are never copied into the durable summary.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ModelRequestTrace {
    pub provider: String,
    pub model: String,
    pub started_at_ms: u64,
    pub context_window: Option<usize>,
    pub input_tokens: Option<usize>,
    pub cached_tokens: Option<usize>,
    pub output_tokens: Option<usize>,
    pub duration_ms: Option<u64>,
    pub ttft_ms: Option<u64>,
    pub retried: Option<u32>,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub masked_values: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub masking_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response: Option<Value>,
}

/// A window snapshot and the counters for a multi-request turn describe
/// different things. Never use the latter to fill in missing window usage.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ExternalUsageScope {
    Turn,
    LastRequest,
    Reported,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextParts {
    pub messages: u64,
    pub tools: u64,
    pub other: u64,
}

impl ContextParts {
    fn from_snapshot(snapshot: &Value) -> Option<Self> {
        let prompt = snapshot["promptTokens"].as_u64()?;
        let prefix = snapshot["nonMessageTokens"].as_u64()?;
        let tools = snapshot["toolSchemaTokens"].as_u64()?;
        Some(Self {
            messages: prompt.checked_sub(prefix)?,
            tools,
            other: prefix.checked_sub(tools)?,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalUsageTrace {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<ContextParts>,
    #[serde(default)]
    pub recovered: bool,
    pub context_tokens: Option<u64>,
    pub context_window: Option<u64>,
    pub occupancy: bool,
    pub scope: ExternalUsageScope,
    pub input_tokens: Option<u64>,
    pub cached_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

impl ExternalUsageTrace {
    fn from_result(result: &Value) -> Option<Self> {
        let ctx = &result["context_usage"];
        let turn = &result["turn_usage"];
        let reported = &result["reported_usage"];
        let has_counts = |v: &Value| ["input", "cached", "output"].iter().any(|k| v[*k].is_u64());
        let (scope, counters) = if has_counts(turn) {
            (ExternalUsageScope::Turn, turn)
        } else if has_counts(reported) {
            (ExternalUsageScope::Reported, reported)
        } else {
            (ExternalUsageScope::LastRequest, ctx)
        };
        let occupancy = ctx["source"] == "window";
        let context_tokens = ctx["input"].as_u64().or_else(|| turn["last_input"].as_u64());
        let context_window = ctx["window"].as_u64().filter(|n| *n > 0);
        if context_tokens.is_none() && context_window.is_none() && !has_counts(counters) {
            return None;
        }
        Some(Self {
            parts: ContextParts::from_snapshot(&ctx["snapshot"]),
            recovered: false,
            context_tokens,
            context_window,
            occupancy,
            scope,
            input_tokens: if occupancy && scope == ExternalUsageScope::LastRequest {
                None
            } else {
                counters["input"].as_u64()
            },
            cached_tokens: counters["cached"].as_u64(),
            output_tokens: counters["output"].as_u64(),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TurnTrace {
    #[serde(skip)]
    pub(crate) usage_checked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_usage: Option<ExternalUsageTrace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requests: Vec<ModelRequestTrace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default)]
    pub archived: bool,
    pub id: String,
    /// One of: "chat" | "swarm" | "galaxia_lead" | "galaxia_worker" | "galaxia_mcp" | "mission" | "stella" | "background"
    pub caller: String,
    pub agent: String,
    pub canonical_agent: String,
    pub cwd: String,
    pub session_id: String,
    /// e.g. "herdr-acp" | "custom-acp" | "codex-cli" | "claude-cli" | "streaming-cli" | "legacy-cli" | "native-agent" | "stella-llm"
    pub transport: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_reason: Option<String>,
    pub permission_mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    pub prompt_preview: String,
    pub prompt_chars: usize,
    pub injected_chars: usize,
    pub reply_chars: usize,
    /// One of: "running" | "ok" | "error" | "cancelled"
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub started_at_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    pub stages: Vec<TraceStage>,
}

#[derive(Debug, Clone)]
pub(crate) struct TraceHandle {
    id: String,
}

impl TraceHandle {
    pub(crate) fn start(
        caller: &str,
        agent: &str,
        canonical_agent: &str,
        cwd: &str,
        session_id: &str,
        model: Option<&str>,
        thinking: Option<&str>,
        prompt: &str,
    ) -> Self {
        let now = now_ms();
        let seq = TRACE_SEQ.fetch_add(1, Ordering::Relaxed);
        let id = format!("trace-{now}-{seq}");
        let trace = TurnTrace {
            usage_checked: false,
            external_usage: None,
            requests: Vec::new(),
            prompt: Some(prompt.to_owned()),
            archived: false,
            id: id.clone(),
            caller: caller.to_string(),
            agent: agent.to_string(),
            canonical_agent: canonical_agent.to_string(),
            cwd: cwd.trim().to_string(),
            session_id: session_id.trim().to_string(),
            transport: "resolving".to_string(),
            fallback_reason: None,
            permission_mode: "inherit".to_string(),
            model: model
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            thinking: thinking
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            prompt_preview: truncate_preview(prompt, 180),
            prompt_chars: prompt.chars().count(),
            injected_chars: 0,
            reply_chars: 0,
            status: "running".to_string(),
            error: None,
            started_at_ms: now,
            finished_at_ms: None,
            duration_ms: None,
            stages: Vec::new(),
        };
        if let Ok(mut guard) = TURN_TRACES.lock() {
            if guard.len() >= MAX_TRACES {
                guard.pop_back();
            }
            guard.push_front(trace);
        }
        emit_trace_update(&id);
        Self { id }
    }

    fn mutate(&self, f: impl FnOnce(&mut TurnTrace)) {
        let mut finished = false;
        if let Ok(mut guard) = TURN_TRACES.lock() {
            if let Some(t) = guard.iter_mut().find(|item| item.id == self.id) {
                f(t);
                finished = t.finished_at_ms.is_some();
            }
        }
        emit_trace_update(&self.id);
        if finished {
            if let Err(err) = save_history() {
                eprintln!("保存调用链路摘要失败 {err}");
            }
        }
    }

    pub(crate) fn worker_snapshot(&self) -> Option<TurnTrace> {
        TURN_TRACES.lock().ok()?.iter().find(|t| t.id==self.id).cloned()
    }

    pub(crate) fn merge_worker_snapshot(&self, trace: TurnTrace, stage_prefix:usize) {
        // The desktop owns the outer turn's identity and final status.
        self.mutate(|t| {
            t.requests=trace.requests;
            t.stages.truncate(stage_prefix);
            t.stages.extend(trace.stages);
            t.injected_chars=trace.injected_chars;
        });
    }

    pub(crate) fn begin_model_request(&self, provider: &str, model: &str, context_window: Option<usize>) {
        self.mutate(|t| t.requests.push(ModelRequestTrace {
            provider: provider.into(), model: model.into(), context_window,
            started_at_ms: now_ms(), status: "running".into(), ..Default::default()
        }));
    }

    pub(crate) fn model_request_masking(&self, count: usize, milliseconds: Option<u64>) {
        self.mutate(|t| {
            if let Some(r) = t.requests.last_mut().filter(|r| r.status == "running") {
                r.masked_values = Some(count);
                r.masking_ms = milliseconds;
            }
        });
    }

    pub(crate) fn model_request_body(&self, payload: &Map<String, Value>) {
        self.mutate(|t| {
            if let Some(r) = t.requests.last_mut().filter(|r| r.status == "running") {
                // Only the JSON body, never authentication headers, URLs or provider configuration.
                r.request = Some(Value::Object(payload.clone()));
            }
        });
    }

    pub(crate) fn finish_model_request(&self, turn: Option<&crate::plugins::ChatCompletionTurn>,
        duration_ms: u64, ttft_ms: Option<u64>, retried: Option<u32>, context_window: Option<usize>) {
        self.mutate(|t| {
            if let Some(r) = t.requests.last_mut().filter(|r| r.status == "running") {
                r.duration_ms = Some(duration_ms);
                r.ttft_ms = ttft_ms;
                r.retried = retried;
                r.context_window = context_window.or(r.context_window);
                r.status = if turn.is_some() { "ok" } else { "error" }.into();
                if let Some(turn) = turn {
                    if !turn.model.is_empty() { r.model = turn.model.clone(); }
                    r.input_tokens = turn.prompt_tokens;
                    r.cached_tokens = turn.cached_tokens;
                    r.output_tokens = turn.completion_tokens;
                    r.response = Some(json!({
                        "content": turn.content, "tool_calls": turn.tool_calls,
                        "finish_reason": turn.finish_reason,
                    }));
                }
            }
        });
    }

    pub(crate) fn set_transport(&self, transport: &str, fallback_reason: Option<String>) {
        let transport = transport.to_string();
        self.mutate(|t| {
            t.transport = transport;
            if fallback_reason.is_some() {
                t.fallback_reason = fallback_reason;
            }
        });
    }

    pub(crate) fn set_permission_mode(&self, mode: &str) {
        let mode = mode.trim().to_string();
        if mode.is_empty() {
            return;
        }
        self.mutate(|t| t.permission_mode = mode);
    }

    pub(crate) fn stage(
        &self,
        component: &str,
        action: &str,
        status: &str,
        chars: usize,
        detail: impl Into<String>,
        preview: Option<&str>,
    ) {
        let detail = detail.into();
        let preview = preview
            .filter(|p| !p.is_empty())
            .map(str::to_owned);
        let stage = TraceStage {
            component: component.to_string(),
            action: action.to_string(),
            status: status.to_string(),
            chars,
            detail,
            preview,
            at_ms: now_ms(),
        };
        self.mutate(|t| {
            if status == "injected" {
                t.injected_chars = t.injected_chars.saturating_add(chars);
            }
            t.stages.push(stage);
        });
    }

    // ACP only sends static app context when a connection first sees it.
    pub(crate) fn mark_static_context_reused(&self, context: &str) {
        self.mutate(|t| {
            if let Some(stage) = t.stages.iter_mut().find(|s| s.status == "injected"
                && s.preview.as_deref() == Some(context)) {
                t.injected_chars = t.injected_chars.saturating_sub(stage.chars);
                stage.status = "dedup".into();
                stage.detail = "ACP 连接已收到相同上下文，本轮未重复注入".into();
                stage.chars = 0;
                stage.preview = None;
            }
        });
    }

    pub(crate) fn observe_external(&self, result: &Value) {
        if let Some(usage) = ExternalUsageTrace::from_result(result) {
            self.mutate(|t| {
                if let Some(model) = result["actual_model"].as_str().filter(|m| !m.is_empty()) {
                    t.model = Some(model.to_owned());
                }
                t.external_usage = Some(usage);
            });
        }
    }

    pub(crate) fn finish_ok(&self, reply_chars: usize) {
        let now = now_ms();
        self.mutate(|t| {
            t.status = "ok".to_string();
            t.reply_chars = reply_chars;
            t.finished_at_ms = Some(now);
            t.duration_ms = Some(now.saturating_sub(t.started_at_ms));
        });
    }

    pub(crate) fn finish_err(&self, err: &str) {
        let now = now_ms();
        let msg = truncate_preview(err, 400);
        self.mutate(|t| {
            t.status = "error".to_string();
            if let Some(r) = t.requests.last_mut().filter(|r| r.status == "running") {
                r.status = "error".into();
                r.duration_ms = Some(now.saturating_sub(r.started_at_ms));
            }
            t.error = Some(msg);
            t.finished_at_ms = Some(now);
            t.duration_ms = Some(now.saturating_sub(t.started_at_ms));
        });
    }

    pub(crate) fn finish_cancelled(&self) {
        let now = now_ms();
        self.mutate(|t| {
            t.status = "cancelled".to_string();
            if let Some(r) = t.requests.last_mut().filter(|r| r.status == "running") {
                r.status = "cancelled".into();
                r.duration_ms = Some(now.saturating_sub(r.started_at_ms));
            }
            t.error = Some("用户已中止".to_string());
            t.finished_at_ms = Some(now);
            t.duration_ms = Some(now.saturating_sub(t.started_at_ms));
        });
    }
}

/// Prepared turn context produced by the single unified engine.
/// Used by interactive chat (`dispatch_chat_turn`), Galaxia rooms, Missions, and Dispersion.
pub(crate) struct PreparedTurnContext {
    pub custom_cmd: Option<String>,
    pub plugin_cfg: AgentPluginConfig,
    pub system_prompt: Option<String>,
    pub memory_block: Option<String>,
    pub is_resumed: bool,
}

/// Single unified context builder for all non-Stella Agent invocations.
/// Guarantees:
/// - Lumen is NEVER passively injected into Coding Agent prompts.
/// - Mirage reads strictly from in-memory `AppState.mirage_state` and defaults to off for Coding Agents.
/// - Per-call `permission_mode` overrides `plugin_cfg.permission_mode` consistently across all callers.
/// - Every component participation (injected / skipped / dedup) is recorded into `TraceHandle`.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn prepare_turn_context(
    state: &AppState,
    trace: &TraceHandle,
    agent: &str,
    cwd: &str,
    prompt: &str,
    dedup_session_id: &str,
    agent_session_id: Option<&str>,
    permission_mode_override: Option<&str>,
    enforce_enabled: bool,
) -> Result<PreparedTurnContext, String> {
    let is_resumed = agent_session_id
        .map(str::trim)
        .is_some_and(|s| !s.is_empty() && !s.starts_with("hub-"));

    let (
        custom_cmd,
        mut plugin_cfg,
        iris_enabled,
        has_mcp,
        lumen_disabled,
        mirage_disabled,
        mirage_enabled_for_agent,
        system_prompt,
        raw_memory,
    ) = {
        let cfg = state.config.read().await;
        let mirage = state.mirage_state.read().await;
        let custom_cmd = herdr::custom_agent_command_for(&cfg, agent);
        if enforce_enabled {
            herdr::check_agent_dispatch_allowed_for(&cfg, agent, custom_cmd.is_some())?;
        }
        let has_mcp = custom_cmd.is_none() && state.mcp.is_some() &&
            (enforce_enabled || super::agents::adapter_for(agent).headless_injected_mcp());
        let iris_enabled = !cfg.plugins.is_plugin_disabled("iris");
        let lumen_disabled = cfg.plugins.is_plugin_disabled("lumen");
        let mirage_disabled = cfg.plugins.is_plugin_disabled("mirage");
        let mirage_enabled_for_agent =
            crate::plugins::mirage::is_enabled_for_target(&cfg.plugins, agent);

        let (sys_prompt, mem_block) = crate::agent_hooks::build_turn_context_hooks(
            &state.config_path,
            &cfg.plugins,
            &mirage,
            agent,
            cwd,
            prompt,
            has_mcp,
        );
        (
            custom_cmd,
            cfg.plugins.agent_config(agent),
            iris_enabled,
            has_mcp,
            lumen_disabled,
            mirage_disabled,
            mirage_enabled_for_agent,
            sys_prompt,
            mem_block,
        )
    };

    // Apply per-call permission_mode override consistently (fixes Galaxia fake permission_mode).
    if let Some(mode) = permission_mode_override
        .map(str::trim)
        .filter(|m| !m.is_empty() && *m != "inherit")
    {
        plugin_cfg.permission_mode = mode.to_string();
    }
    let effective_perm = if plugin_cfg.permission_mode.trim().is_empty() {
        "inherit"
    } else {
        plugin_cfg.permission_mode.trim()
    };
    trace.set_permission_mode(effective_perm);

    // Record static system prompt (Iris + MCP Bridge)
    if let Some(ref sys) = system_prompt {
        let chars = sys.chars().count();
        let label = match (iris_enabled, has_mcp) {
            (true, true) => "Iris + MCP Bridge",
            (true, false) => "Iris",
            (false, true) => "MCP Bridge",
            (false, false) => "System Prompt",
        };
        trace.stage(
            label,
            "注入静态系统提示词",
            "injected",
            chars,
            format!("已注入静态提示词（{chars} 字）"),
            Some(sys),
        );
    } else {
        trace.stage(
            "Iris / MCP Bridge",
            "跳过静态提示词",
            "skipped",
            0,
            "Iris 已禁用且未启用 MCP Bridge",
            None,
        );
    }

    // Explicitly record Lumen as NOT passively injected
    trace.stage(
        "Lumen",
        "未被动注入",
        "skipped",
        0,
        if lumen_disabled {
            "Lumen 插件已禁用"
        } else {
            "按规范不向 Coding Agent 被动注入 Lumen（仅后台更新状态供 UI 与按需读取）"
        },
        None,
    );

    // Record Mirage + Context Dedup
    let memory_block = if let Some(ref mem) = raw_memory {
        let mem_chars = mem.chars().count();
        let deduped = crate::agent_hooks::dedup_session_turn_context(
            dedup_session_id,
            is_resumed && custom_cmd.is_none(),
            Some(mem.clone()),
        );
        if let Some(ref kept) = deduped {
            trace.stage(
                "Mirage",
                "注入长期记忆（内存态检索）",
                "injected",
                kept.chars().count(),
                format!("已为 {agent} 注入长期记忆（{} 字）", kept.chars().count()),
                Some(kept),
            );
        } else {
            trace.stage(
                "Context Dedup",
                "复聊去重跳过",
                "dedup",
                0,
                format!("与本会话上一次注入的 Mirage 记忆（{mem_chars} 字）一致，已跳过重复注入"),
                None,
            );
        }
        deduped
    } else {
        let reason = if mirage_disabled {
            "Mirage 插件已禁用"
        } else if !mirage_enabled_for_agent {
            "Mirage 默认仅对 Stella 开启，当前 Coding Agent 已关闭"
        } else {
            "当前无匹配或置顶的长期记忆条目"
        };
        trace.stage("Mirage", "未注入记忆", "skipped", 0, reason, None);
        None
    };

    Ok(PreparedTurnContext {
        custom_cmd,
        plugin_cfg,
        system_prompt,
        memory_block,
        is_resumed,
    })
}

/// Request parameters for headless / non-chat-window invocations
/// (Galaxia rooms, Galaxia lead/workers/MCP, Missions, Background tasks).
pub(crate) struct HeadlessInvokeRequest<'a> {
    pub caller: &'a str,
    pub agent: &'a str,
    pub cwd: Option<&'a str>,
    pub agent_session_id: Option<&'a str>,
    pub model: Option<&'a str>,
    pub thinking: Option<&'a str>,
    pub permission_mode: Option<&'a str>,
    pub ephemeral: bool,
    pub prompt: &'a str,
    pub limit: TurnLimit,
    pub subagent_ext_path: Option<&'a PathBuf>,
    pub hypernova_worker:Option<&'a super::hypernova::WorkerScope>,
}

/// Single unified headless execution engine.
/// Routes Aureole, Custom/Registry ACP plugins, and Built-in Agents through one
/// consistent pipeline with full `permission_mode` support, context dedup commit, and tracing.
pub(crate) async fn invoke_headless(
    state: &AppState,
    req: HeadlessInvokeRequest<'_>,
) -> Result<AgentTurnResult, String> {
    if req.prompt.trim().is_empty() {
        return Err("Agent 指令不能为空".to_string());
    }
    let canonical = crate::plugins::agents::canonical_key(req.agent).unwrap_or(req.agent);
    let trace = TraceHandle::start(
        req.caller,
        req.agent,
        canonical,
        req.cwd.unwrap_or(""),
        req.agent_session_id.unwrap_or(""),
        req.model,
        req.thinking,
        req.prompt,
    );

    // 1. Aureole
    if super::aureole_agent::is_native(req.agent) {
        trace.set_transport("native-agent", None);
        trace.stage(
            "Aureole",
            "内置模型工具循环",
            "active",
            0,
            "后台协作使用只读工具，不提供交互审批",
            None,
        );
        let res = if let Some(worker)=req.hypernova_worker{
            Box::pin(super::aureole_agent::headless_hypernova_worker(state,req.cwd,req.model,req.thinking,req.prompt,
                matches!(req.limit,TurnLimit::Collaboration),&trace,worker,None)).await
        }else{match req.limit {
            TurnLimit::Collaboration => {
                Box::pin(super::aureole_agent::headless_collaboration(
                    state,
                    req.cwd,
                    req.model,
                    req.thinking,
                    req.prompt,
                    &trace,
                ))
                .await
            }
            TurnLimit::Background => {
                Box::pin(super::aureole_agent::headless(
                    state,
                    req.cwd,
                    req.model,
                    req.thinking,
                    req.prompt,
                    &trace,
                ))
                .await
            }
        }};
        match &res {
            Ok(out) => trace.finish_ok(out.reply.chars().count()),
            Err(err) => trace.finish_err(err),
        }
        return res;
    }

    // 2. Installed Custom / ACP Registry Plugin
    if let Some(custom) = herdr::onboarding::installed(state, req.agent).await? {
        let transport = custom
            .adapter
            .as_ref()
            .map(|a| a.transport.as_str())
            .unwrap_or("cli");
        let transport_label = if transport == "acp" {
            "herdr-acp (custom/registry)"
        } else {
            "custom-adapter-cli"
        };
        trace.set_transport(transport_label, None);
        trace.stage(
            "Agent Adapter",
            "调用扩展/Registry 插件",
            "active",
            0,
            format!("插件 {} · 传输 {}", custom.id, transport),
            None,
        );
        let session = AgentChatSession {
            agent: custom.id.clone(),
            cwd: req.cwd.unwrap_or("").to_string(),
            agent_session_id: req.agent_session_id.map(str::to_owned),
            ..Default::default()
        };
        let turn = Box::pin(herdr::onboarding::send(
            None,
            state,
            &custom,
            &session,
            req.prompt,
            req.model,
            req.thinking,
            req.permission_mode,
            &[],
            req.ephemeral,
            &trace,
        ));
        let usage = crate::plugins::gateway::external_usage::ExternalTurn::start(
            state, canonical, req.agent_session_id.unwrap_or_default(), req.model);
        let res = turn.await;
        usage.finish_traced(res.as_ref().map_err(String::as_str), &trace);
        return match res {
            Ok(value) => {
                let reply = value["reply"].as_str().unwrap_or_default().to_string();
                trace.finish_ok(reply.chars().count());
                Ok(AgentTurnResult {
                    reply,
                    agent_session_id: value["agent_session_id"].as_str().map(str::to_owned),
                    mode: transport.to_string(),
                    ..Default::default()
                })
            }
            Err(err) => {
                trace.finish_err(&err);
                Err(err)
            }
        };
    }

    // 3. Built-in or legacy custom CLI agent
    let prepared = match Box::pin(prepare_turn_context(
        state,
        &trace,
        req.agent,
        req.cwd.unwrap_or(""),
        req.prompt,
        req.agent_session_id.unwrap_or(""),
        req.agent_session_id,
        req.permission_mode,
        false,
    ))
    .await
    {
        Ok(p) => p,
        Err(err) => {
            trace.finish_err(&err);
            return Err(err);
        }
    };

    let transport_label = if prepared.custom_cmd.is_some() {
        "custom-cli"
    } else {
        super::agents::adapter_for(req.agent).headless_transport().unwrap_or("headless-cli")
    };
    trace.set_transport(
        transport_label,
        if transport_label == "headless-cli" {
            Some("无头协作通道（群聊/分光/任务）使用本地管道执行".to_string())
        } else {
            None
        },
    );
    trace.stage(
        "Execution",
        "执行内置 Agent 回合",
        "active",
        0,
        format!(
            "传输={transport_label} · permission_mode={}",
            if prepared.plugin_cfg.permission_mode.trim().is_empty() {
                "inherit"
            } else {
                prepared.plugin_cfg.permission_mode.trim()
            }
        ),
        None,
    );

    let usage = crate::plugins::gateway::external_usage::ExternalTurn::start(
        state, canonical, req.agent_session_id.unwrap_or_default(), req.model);
    let res = Box::pin(herdr::run_prepared_headless_turn(
        state,
        req.agent,
        req.cwd,
        req.agent_session_id,
        req.model,
        req.thinking,
        req.ephemeral,
        req.prompt,
        req.limit,
        req.subagent_ext_path,
        prepared,
    ))
    .await;

    let metadata = res.as_ref().map(|out| json!({"actual_model": out.actual_model, "turn_usage": out.turn_usage}));
    usage.finish_traced(metadata.as_ref().map_err(|err| err.as_str()), &trace);
    match &res {
        Ok(out) => trace.finish_ok(out.reply.chars().count()),
        Err(err) => trace.finish_err(err),
    }
    res
}

#[tauri::command]
pub async fn agent_engine_list_traces(state: tauri::State<'_, AppState>) -> Result<Vec<TurnTrace>, String> {
    history::recover(&state).await;
    let guard = TURN_TRACES
        .lock()
        .map_err(|_| "读取调用链路记录失败".to_string())?;
    Ok(guard.iter().cloned().collect())
}

#[tauri::command]
pub async fn agent_engine_clear_traces() -> Result<(), String> {
    if let Ok(mut guard) = TURN_TRACES.lock() {
        guard.clear();
    }
    emit_trace_update("cleared");
    save_history()
}

#[cfg(test)]
mod trace_tests {
    use super::*;

    #[test]
    fn external_trace_keeps_window_and_turn_separate() {
        use crate::plugins::gateway::external_usage::{acp_context, acp_counters};
        let snapshot = acp_context(&json!({"used":3150, "size":32768}), &json!("qwen")).unwrap();
        let (turn, reported) = acp_counters("omp", &json!({
            "inputTokens":1200, "cachedReadTokens":4500, "cachedWriteTokens":300, "outputTokens":330
        }));
        assert!(reported.is_null());
        let usage = ExternalUsageTrace::from_result(&json!({
            "context_usage":snapshot, "turn_usage":turn
        })).unwrap();
        assert!(usage.occupancy);
        assert_eq!(usage.context_tokens, Some(3150));
        assert_eq!(usage.context_window, Some(32768));
        assert_eq!(usage.scope, ExternalUsageScope::Turn);
        assert_eq!(usage.input_tokens, Some(6000));
        assert_eq!(usage.cached_tokens, Some(4500));
        assert_eq!(usage.output_tokens, Some(330));
        let only_counts = ExternalUsageTrace::from_result(&json!({"turn_usage":turn})).unwrap();
        assert_eq!(only_counts.context_tokens, None);
        let (turn, reported) = acp_counters("custom", &json!({"inputTokens":7000,"cachedReadTokens":5000,"outputTokens":110,"totalTokens":7110}));
        assert!(turn.is_null());
        let agent = ExternalUsageTrace::from_result(&json!({"reported_usage":reported})).unwrap();
        assert_eq!(agent.scope, ExternalUsageScope::Reported);
        assert_eq!(agent.input_tokens, Some(7000));
        assert_eq!(agent.context_tokens, None);
    }

    #[test]
    fn zero_usage_is_not_missing_or_a_cache_denominator() {
        use crate::plugins::gateway::external_usage::{acp_context, acp_counters};
        let ctx = acp_context(&json!({"used":0,"size":8192}), &Value::Null).unwrap();
        assert!(acp_context(&json!({"used":-1,"size":8192}), &Value::Null).is_none());
        let usage = ExternalUsageTrace::from_result(&json!({"context_usage":ctx})).unwrap();
        assert_eq!(usage.context_tokens, Some(0));
        assert_eq!(usage.input_tokens, None);
        assert_eq!(usage.cached_tokens, None);
        assert!(ExternalUsageTrace::from_result(&json!({"turn_usage":{"input":null}})).is_none());
        let (turn, _) = acp_counters("omp", &json!({"inputTokens":900,"outputTokens":99}));
        assert_eq!(turn["cached"], 0);
    }

    #[test]
    fn latest_input_survives_multiple_pi_requests_and_codex_snapshots() {
        use crate::plugins::gateway::external_usage::accumulate_pi_usage;
        let mut total = Value::Null;
        for input in [40, 80] {
            accumulate_pi_usage(&mut total, &json!({"input":input,"cacheRead":20,"cacheWrite":5,"output":7}));
        }
        let usage = ExternalUsageTrace::from_result(&json!({"turn_usage":total})).unwrap();
        assert_eq!(usage.context_tokens, Some(105));
        assert_eq!(usage.input_tokens, Some(170));
        assert_eq!(usage.cached_tokens, Some(40));
        assert_eq!(usage.output_tokens, Some(14));
        assert!(!usage.occupancy);
        let last = ExternalUsageTrace::from_result(&json!({"context_usage":{
            "input":7200,"cached":7100,"output":400,"window":64000,"source":"input"
        }})).unwrap();
        assert_eq!(last.scope, ExternalUsageScope::LastRequest);
        assert_eq!(last.context_tokens, Some(7200));
        assert_eq!(last.cached_tokens, Some(7100));
    }

    #[test]
    fn summary_retains_request_metrics_but_not_content() {
        let trace = TurnTrace {
            prompt: Some("private prompt".into()),
            external_usage: ExternalUsageTrace::from_result(&json!({
                "context_usage":{"input":888,"window":4096,"extra":"private metadata"},
                "turn_usage":{"input":1240,"cached":0,"output":22,"tool":"private tool"}
            })),
            requests: vec![ModelRequestTrace {
                input_tokens: Some(100),
                cached_tokens: Some(80),
                request: Some(json!({"messages":[{"content":"private message"}]})),
                response: Some(json!({"content":"private response"})),
                ..Default::default()
            }],
            ..Default::default()
        };
        let archived = summary(&trace);
        assert!(archived.archived);
        assert!(archived.prompt.is_none());
        assert!(archived.requests[0].request.is_none());
        assert!(archived.requests[0].response.is_none());
        assert_eq!(archived.requests[0].input_tokens, Some(100));
        assert_eq!(archived.requests[0].cached_tokens, Some(80));
        assert_eq!(archived.external_usage.as_ref().unwrap().context_tokens, Some(888));
        assert_eq!(archived.external_usage.as_ref().unwrap().cached_tokens, Some(0));
        let mut old = serde_json::to_value(&archived).unwrap();
        old.as_object_mut().unwrap().remove("external_usage");
        assert!(serde_json::from_value::<TurnTrace>(old).unwrap().external_usage.is_none());
        assert!(!serde_json::to_string(&archived).unwrap().contains("private"));
    }
}

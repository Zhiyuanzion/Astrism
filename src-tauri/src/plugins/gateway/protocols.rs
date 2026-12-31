use super::{normalize_models_payload, ChatCompletionTurn, Endpoint, ModelItem, ToolCallItem};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Protocol {
    #[default]
    Openai,
    Anthropic,
    Gemini,
}

impl Protocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Protocol::Openai => "openai",
            Protocol::Anthropic => "anthropic",
            Protocol::Gemini => "gemini",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ProviderPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub protocol: Protocol,
    pub default_url: &'static str,
    pub key_placeholder: &'static str,
    pub sample_models: &'static str,
    pub category: &'static str,
    pub description: &'static str,
}

pub fn provider_presets() -> Vec<ProviderPreset> {
    vec![
        ProviderPreset {
            id: "openai",
            name: "OpenAI",
            protocol: Protocol::Openai,
            default_url: "https://api.openai.com/v1",
            key_placeholder: "sk-...",
            sample_models: "gpt-4.1, gpt-4.1-mini, o3, o4-mini",
            category: "global",
            description: "OpenAI 官方 Chat Completions 接口",
        },
        ProviderPreset {
            id: "anthropic",
            name: "Anthropic (Claude)",
            protocol: Protocol::Anthropic,
            default_url: "https://api.anthropic.com/v1",
            key_placeholder: "sk-ant-...",
            sample_models: "claude-opus-4-6, claude-sonnet-4-6, claude-haiku-4-5",
            category: "global",
            description: "原生 Anthropic Messages API（支持 Thinking 与 Prompt Cache）",
        },
        ProviderPreset {
            id: "gemini",
            name: "Google Gemini",
            protocol: Protocol::Gemini,
            default_url: "https://generativelanguage.googleapis.com/v1beta",
            key_placeholder: "AIza...",
            sample_models: "gemini-2.5-pro, gemini-2.5-flash",
            category: "global",
            description: "原生 Google Gemini API（支持 Thinking 与工具调用）",
        },
        ProviderPreset {
            id: "deepseek",
            name: "DeepSeek",
            protocol: Protocol::Openai,
            default_url: "https://api.deepseek.com/v1",
            key_placeholder: "sk-...",
            sample_models: "deepseek-chat, deepseek-reasoner",
            category: "china",
            description: "DeepSeek 官方开放平台",
        },
        ProviderPreset {
            id: "qwen",
            name: "通义千问 (DashScope)",
            protocol: Protocol::Openai,
            default_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
            key_placeholder: "sk-...",
            sample_models: "qwen-max, qwen-plus, qwen3-coder-plus",
            category: "china",
            description: "阿里云百炼 OpenAI 兼容模式",
        },
        ProviderPreset {
            id: "zhipu",
            name: "智谱 GLM",
            protocol: Protocol::Openai,
            default_url: "https://open.bigmodel.cn/api/paas/v4",
            key_placeholder: "智谱 API Key",
            sample_models: "glm-4.5, glm-4-plus, glm-4-flash",
            category: "china",
            description: "智谱开放平台 BigModel API",
        },
        ProviderPreset {
            id: "moonshot",
            name: "Moonshot (Kimi)",
            protocol: Protocol::Openai,
            default_url: "https://api.moonshot.cn/v1",
            key_placeholder: "sk-...",
            sample_models: "kimi-k2-0711-preview, moonshot-v1-auto",
            category: "china",
            description: "月之暗面 Kimi 开放平台",
        },
        ProviderPreset {
            id: "siliconflow",
            name: "硅基流动 (SiliconFlow)",
            protocol: Protocol::Openai,
            default_url: "https://api.siliconflow.cn/v1",
            key_placeholder: "sk-...",
            sample_models: "deepseek-ai/DeepSeek-V3, Qwen/Qwen3-235B-A22B",
            category: "china",
            description: "聚合多款开源大模型的高速推理平台",
        },
        ProviderPreset {
            id: "openrouter",
            name: "OpenRouter",
            protocol: Protocol::Openai,
            default_url: "https://openrouter.ai/api/v1",
            key_placeholder: "sk-or-...",
            sample_models: "anthropic/claude-sonnet-4.6, openai/gpt-4.1, google/gemini-2.5-pro",
            category: "aggregator",
            description: "统一路由全球主流闭源与开源模型",
        },
        ProviderPreset {
            id: "xai",
            name: "xAI (Grok)",
            protocol: Protocol::Openai,
            default_url: "https://api.x.ai/v1",
            key_placeholder: "xai-...",
            sample_models: "grok-3, grok-3-mini",
            category: "global",
            description: "xAI Grok 官方接口",
        },
        ProviderPreset {
            id: "groq",
            name: "Groq",
            protocol: Protocol::Openai,
            default_url: "https://api.groq.com/openai/v1",
            key_placeholder: "gsk_...",
            sample_models: "llama-3.3-70b-versatile, qwen-qwq-32b",
            category: "global",
            description: "超低延迟 LPU 推理服务",
        },
        ProviderPreset {
            id: "ollama",
            name: "Ollama (本地)",
            protocol: Protocol::Openai,
            default_url: "http://127.0.0.1:11434/v1",
            key_placeholder: "本地可留空",
            sample_models: "qwen3:8b, llama3.3",
            category: "local",
            description: "本机 Ollama OpenAI 兼容端点",
        },
        ProviderPreset {
            id: "local",
            name: "LM Studio / llama.cpp",
            protocol: Protocol::Openai,
            default_url: "http://127.0.0.1:1234/v1",
            key_placeholder: "本地可留空",
            sample_models: "",
            category: "local",
            description: "本机 llama.cpp / LM Studio / vLLM 服务",
        },
        ProviderPreset {
            id: "custom",
            name: "自定义接口",
            protocol: Protocol::Openai,
            default_url: "",
            key_placeholder: "可选，按服务端要求填写",
            sample_models: "",
            category: "custom",
            description: "任意兼容 OpenAI / Anthropic / Gemini 协议的中转或私有服务",
        },
    ]
}

const ANTHROPIC_VERSION: &str = "2023-06-01";

pub(super) async fn list_anthropic_models(
    http: &reqwest::Client,
    base_url: &str,
    token: &str,
) -> Result<Vec<ModelItem>, String> {
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    let mut req = http
        .get(&url)
        .header("anthropic-version", ANTHROPIC_VERSION);
    if !token.trim().is_empty() {
        req = req.header("x-api-key", token.trim());
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Anthropic 连接失败: {e}"))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("读取 Anthropic 模型响应失败: {e}"))?;
    if !status.is_success() {
        let detail = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
            .map(|msg| format!(" · {}", super::super::service_message(&msg, token)))
            .unwrap_or_default();
        return Err(format!("Anthropic HTTP {status}{detail}"));
    }
    let payload: Value =
        serde_json::from_str(&body).map_err(|e| format!("Anthropic 模型 JSON 解析失败: {e}"))?;
    Ok(normalize_models_payload(&payload))
}

pub(super) async fn list_gemini_models(
    http: &reqwest::Client,
    base_url: &str,
    token: &str,
) -> Result<Vec<ModelItem>, String> {
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    let mut req = http.get(&url);
    if !token.trim().is_empty() {
        req = req.header("x-goog-api-key", token.trim());
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Gemini 连接失败: {e}"))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("读取 Gemini 模型响应失败: {e}"))?;
    if !status.is_success() {
        let detail = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
            .map(|msg| format!(" · {}", super::super::service_message(&msg, token)))
            .unwrap_or_default();
        return Err(format!("Gemini HTTP {status}{detail}"));
    }
    let payload: Value =
        serde_json::from_str(&body).map_err(|e| format!("Gemini 模型 JSON 解析失败: {e}"))?;
    let Some(arr) = payload.get("models").and_then(Value::as_array) else {
        return Ok(normalize_models_payload(&payload));
    };
    let mut out = Vec::new();
    for item in arr {
        let Some(obj) = item.as_object() else { continue };
        if let Some(methods) = obj.get("supportedGenerationMethods").and_then(Value::as_array) {
            let supports_gen = methods
                .iter()
                .any(|m| m.as_str() == Some("generateContent") || m.as_str() == Some("streamGenerateContent"));
            if !supports_gen {
                continue;
            }
        }
        let Some(raw_name) = obj.get("name").and_then(Value::as_str) else {
            continue;
        };
        let id = raw_name.strip_prefix("models/").unwrap_or(raw_name).trim().to_string();
        if id.is_empty() {
            continue;
        }
        let display_name = obj
            .get("displayName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| id.clone());
        let context_length = obj.get("inputTokenLimit").and_then(Value::as_u64);
        let reasoning_levels: Vec<String> = obj.get("supportedThinkingLevels")
            .or_else(|| obj.get("reasoning_levels"))
            .and_then(Value::as_array).into_iter().flatten()
            .filter_map(|v| v.as_str().or_else(|| v.get("effort").and_then(Value::as_str)))
            .filter(|level| !level.trim().is_empty()).map(str::to_owned).collect();
        let reasoning = obj.get("thinking").and_then(Value::as_bool)
            .or_else(|| obj.get("reasoning").and_then(Value::as_bool)).unwrap_or(false)
            || !reasoning_levels.is_empty();
        out.push(ModelItem {
            id,
            display_name: display_name.clone(),
            magpie_label: display_name,
            owned_by: "Google".to_string(),
            context_length,
            reasoning,
            reasoning_levels,
        });
    }
    Ok(out)
}

fn content_to_text(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_string();
    }
    if let Some(arr) = v.as_array() {
        let mut out = String::new();
        for part in arr {
            if let Some(t) = part.get("text").and_then(Value::as_str) {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(t);
            }
        }
        return out;
    }
    String::new()
}

fn convert_messages_to_anthropic(messages: &[Value]) -> (Option<String>, Vec<Value>) {
    let mut system_parts = Vec::new();
    let mut out: Vec<(String, Vec<Value>)> = Vec::new();

    for msg in messages {
        let role = msg.get("role").and_then(Value::as_str).unwrap_or("user");
        match role {
            "system" | "developer" => {
                let text = content_to_text(&msg["content"]);
                if !text.trim().is_empty() {
                    system_parts.push(text);
                }
            }
            "assistant" => {
                let mut blocks = Vec::new();
                let text = content_to_text(&msg["content"]);
                if !text.is_empty() {
                    blocks.push(json!({ "type": "text", "text": text }));
                }
                if let Some(tcs) = msg.get("tool_calls").and_then(Value::as_array) {
                    for (idx, tc) in tcs.iter().enumerate() {
                        let id = tc
                            .get("id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("toolu_{idx}"));
                        let name = tc["function"]["name"].as_str().unwrap_or("tool");
                        let raw_args = tc["function"]["arguments"].as_str().unwrap_or("{}");
                        let input: Value =
                            serde_json::from_str(raw_args).unwrap_or_else(|_| json!({}));
                        blocks.push(json!({
                            "type": "tool_use",
                            "id": id,
                            "name": name,
                            "input": input
                        }));
                    }
                }
                if !blocks.is_empty() {
                    if let Some(last) = out.last_mut().filter(|(r, _)| r == "assistant") {
                        last.1.extend(blocks);
                    } else {
                        out.push(("assistant".into(), blocks));
                    }
                }
            }
            "tool" => {
                let tool_use_id = msg
                    .get("tool_call_id")
                    .and_then(Value::as_str)
                    .unwrap_or("toolu_0");
                let content = content_to_text(&msg["content"]);
                let block = json!({
                    "type": "tool_result",
                    "tool_use_id": tool_use_id,
                    "content": content
                });
                if let Some(last) = out.last_mut().filter(|(r, _)| r == "user") {
                    last.1.push(block);
                } else {
                    out.push(("user".into(), vec![block]));
                }
            }
            _ => {
                let text = content_to_text(&msg["content"]);
                let block = json!({ "type": "text", "text": text });
                if let Some(last) = out.last_mut().filter(|(r, _)| r == "user") {
                    last.1.push(block);
                } else {
                    out.push(("user".into(), vec![block]));
                }
            }
        }
    }

    let system = if system_parts.is_empty() {
        None
    } else {
        Some(system_parts.join("\n\n"))
    };
    let converted = out
        .into_iter()
        .map(|(role, content)| json!({ "role": role, "content": content }))
        .collect();
    (system, converted)
}

fn convert_tools_to_anthropic(tools: &[Value]) -> Vec<Value> {
    tools
        .iter()
        .filter_map(|t| {
            let func = t.get("function").unwrap_or(t);
            let name = func.get("name").and_then(Value::as_str)?;
            let description = func.get("description").and_then(Value::as_str).unwrap_or("");
            let input_schema = func
                .get("parameters")
                .cloned()
                .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
            Some(json!({
                "name": name,
                "description": description,
                "input_schema": input_schema
            }))
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn stream_anthropic_chat(
    http: &reqwest::Client,
    cfg: &Endpoint,
    model: &str,
    reasoning_effort: Option<&str>,
    messages: Vec<Value>,
    tools: Option<&[Value]>,
    timeout_secs: Option<u64>,
    delta_sink: &dyn super::super::DeltaSink,
    started_at: Instant,
) -> Result<(ChatCompletionTurn, Option<u64>), String> {
    let clean_base = cfg.base_url.trim().trim_end_matches('/');
    let collaboration = timeout_secs.is_none();
    let http = if collaboration {
        super::super::collaboration_http_client()
    } else {
        http
    };
    let url = format!("{clean_base}/messages");
    let (system, converted_messages) = convert_messages_to_anthropic(&messages);
    let mut payload = serde_json::Map::new();
    payload.insert("model".into(), json!(model));
    payload.insert("messages".into(), json!(converted_messages));
    payload.insert("stream".into(), json!(true));

    let mut max_tokens: u64 = 8192;
    if let Some(effort) = reasoning_effort.map(str::trim).filter(|s| !s.is_empty() && *s != "none") {
        let budget = match effort {
            "low" => 2048,
            "medium" => 6144,
            "high" => 12288,
            "xhigh" | "max" => 24576,
            _ => 4096,
        };
        max_tokens = budget + 4096;
        payload.insert(
            "thinking".into(),
            json!({ "type": "enabled", "budget_tokens": budget }),
        );
    }
    payload.insert("max_tokens".into(), json!(max_tokens));
    if let Some(sys) = system {
        payload.insert("system".into(), json!(sys));
    }
    if let Some(t) = tools.filter(|t| !t.is_empty()) {
        let converted = convert_tools_to_anthropic(t);
        if !converted.is_empty() {
            payload.insert("tools".into(), json!(converted));
        }
    }

    delta_sink.request(&payload);
    let mut req = http
        .post(&url)
        .header(reqwest::header::USER_AGENT, super::request_user_agent(delta_sink))
        .header("anthropic-version", ANTHROPIC_VERSION)
        .json(&Value::Object(payload));
    if let Some(timeout_secs) = timeout_secs {
        req = req.timeout(Duration::from_secs(timeout_secs));
    }
    if !cfg.token.trim().is_empty() {
        req = req.header("x-api-key", cfg.token.trim());
    }
    let sent = if collaboration {
        tokio::time::timeout(crate::commands::herdr::COLLABORATION_IDLE_LIMIT, req.send())
            .await
            .map_err(|_| "Anthropic 连续 20 分钟未收到响应头；请求可能已送达，未自动重试".to_string())?
    } else {
        req.send().await
    };
    let mut resp = sent.map_err(|err| format!("连接 Anthropic 模型接口失败: {err}"))?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let err_msg = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
            .unwrap_or(body);
        return Err(format!(
            "Anthropic HTTP {status} · {}",
            super::super::service_message(&err_msg, &cfg.token)
        ));
    }

    let mut pending = Vec::new();
    let mut accumulated = String::new();
    let mut tool_calls: BTreeMap<usize, ToolCallItem> = BTreeMap::new();
    let mut finish_reason: Option<String> = None;
    let mut prompt_tokens: Option<usize> = None;
    let mut reported_model: Option<String> = None;
    let mut cached_tokens: Option<usize> = None;
    let mut completion_tokens: Option<usize> = None;
    let mut ttft_ms: Option<u64> = None;
    let mut done = false;

    loop {
        let chunk = resp
            .chunk()
            .await
            .map_err(|err| format!("读取 Anthropic 流失败: {err}"))?;
        let bytes = chunk.as_deref().unwrap_or(b"\n");
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            pending.extend_from_slice(part);
            if !part.ends_with(b"\n") {
                continue;
            }
            let data = std::str::from_utf8(&pending)
                .ok()
                .and_then(|line| line.trim().strip_prefix("data:"))
                .map(str::trim);
            if let Some(json_str) = data.filter(|s| !s.is_empty() && *s != "[DONE]") {
                if let Ok(ev) = serde_json::from_str::<Value>(json_str) {
                    let ev_type = ev["type"].as_str().unwrap_or("");
                    match ev_type {
                        "message_start" => {
                            reported_model = ev["message"]["model"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
                            let u = &ev["message"]["usage"];
                            if let Some(n) = u["input_tokens"].as_u64().and_then(|n| usize::try_from(n).ok()) {
                                let cache_read = u["cache_read_input_tokens"].as_u64().unwrap_or(0) as usize;
                                let cache_create = u["cache_creation_input_tokens"].as_u64().unwrap_or(0) as usize;
                                prompt_tokens = Some(n + cache_read + cache_create);
                                cached_tokens = u["cache_read_input_tokens"].as_u64().and_then(|n| usize::try_from(n).ok());
                            }
                        }
                        "content_block_start" => {
                            let idx = ev["index"].as_u64().unwrap_or(0) as usize;
                            let block = &ev["content_block"];
                            if block["type"].as_str() == Some("tool_use") {
                                if ttft_ms.is_none() {
                                    ttft_ms = Some(started_at.elapsed().as_millis() as u64);
                                }
                                tool_calls.insert(
                                    idx,
                                    ToolCallItem {
                                        id: block["id"].as_str().unwrap_or("").to_string(),
                                        name: block["name"].as_str().unwrap_or("").to_string(),
                                        arguments: String::new(),
                                    },
                                );
                            }
                        }
                        "content_block_delta" => {
                            let idx = ev["index"].as_u64().unwrap_or(0) as usize;
                            let delta = &ev["delta"];
                            match delta["type"].as_str().unwrap_or("") {
                                "text_delta" => {
                                    if let Some(t) = delta["text"].as_str().filter(|s| !s.is_empty()) {
                                        if ttft_ms.is_none() {
                                            ttft_ms = Some(started_at.elapsed().as_millis() as u64);
                                        }
                                        accumulated.push_str(t);
                                        delta_sink.emit(t, &accumulated).await;
                                    }
                                }
                                "thinking_delta" => {
                                    if let Some(t) = delta["thinking"].as_str().filter(|s| !s.is_empty()) {
                                        if ttft_ms.is_none() {
                                            ttft_ms = Some(started_at.elapsed().as_millis() as u64);
                                        }
                                        delta_sink.emit_thinking(t).await;
                                    }
                                }
                                "input_json_delta" => {
                                    if let Some(part) = delta["partial_json"].as_str() {
                                        if let Some(tc) = tool_calls.get_mut(&idx) {
                                            tc.arguments.push_str(part);
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        "message_delta" => {
                            if let Some(reason) = ev["delta"]["stop_reason"].as_str() {
                                finish_reason = Some(reason.to_string());
                            }
                            if let Some(n) = ev["usage"]["output_tokens"]
                                .as_u64()
                                .and_then(|n| usize::try_from(n).ok())
                            {
                                completion_tokens = Some(n);
                            }
                        }
                        "message_stop" => {
                            done = true;
                        }
                        "error" => {
                            let msg = ev["error"]["message"]
                                .as_str()
                                .unwrap_or("Anthropic 流返回错误");
                            return Err(format!(
                                "Anthropic 模型流失败：{}；未自动重试",
                                super::super::service_message(msg, &cfg.token)
                            ));
                        }
                        _ => {}
                    }
                }
            }
            pending.clear();
        }
        if chunk.is_none() || done {
            break;
        }
    }

    let final_tools = tool_calls
        .into_iter()
        .filter_map(|(idx, mut tc)| {
            if tc.name.trim().is_empty() {
                return None;
            }
            if tc.id.trim().is_empty() {
                tc.id = format!("toolu_{idx}");
            }
            if tc.arguments.trim().is_empty() {
                tc.arguments = "{}".to_string();
            }
            Some(tc)
        })
        .collect();

    Ok((
        ChatCompletionTurn {
            content: accumulated,
            reasoning_content: String::new(),
            tool_calls: final_tools,
            finish_reason,
            prompt_tokens,
            cached_tokens,
            completion_tokens,
            reported_cost: None,
            model: model.to_string(),
            reported_model,
        },
        ttft_ms,
    ))
}

fn sanitize_gemini_schema(val: &Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut clean = serde_json::Map::new();
            for (k, v) in map {
                if matches!(k.as_str(), "$schema" | "additionalProperties" | "$defs" | "definitions") {
                    continue;
                }
                clean.insert(k.clone(), sanitize_gemini_schema(v));
            }
            Value::Object(clean)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(sanitize_gemini_schema).collect()),
        _ => val.clone(),
    }
}

fn convert_messages_to_gemini(messages: &[Value]) -> (Option<Value>, Vec<Value>) {
    let mut system_parts = Vec::new();
    let mut contents: Vec<Value> = Vec::new();
    let mut tool_names_by_id: std::collections::HashMap<String, String> = std::collections::HashMap::new();

    for msg in messages {
        let role = msg.get("role").and_then(Value::as_str).unwrap_or("user");
        match role {
            "system" | "developer" => {
                let text = content_to_text(&msg["content"]);
                if !text.trim().is_empty() {
                    system_parts.push(json!({ "text": text }));
                }
            }
            "assistant" => {
                let mut parts = Vec::new();
                let text = content_to_text(&msg["content"]);
                if !text.is_empty() {
                    parts.push(json!({ "text": text }));
                }
                if let Some(tcs) = msg.get("tool_calls").and_then(Value::as_array) {
                    for tc in tcs {
                        let id = tc.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                        let name = tc["function"]["name"].as_str().unwrap_or("tool").to_string();
                        if !id.is_empty() {
                            tool_names_by_id.insert(id, name.clone());
                        }
                        let raw_args = tc["function"]["arguments"].as_str().unwrap_or("{}");
                        let args: Value =
                            serde_json::from_str(raw_args).unwrap_or_else(|_| json!({}));
                        parts.push(json!({ "functionCall": { "name": name, "args": args } }));
                    }
                }
                if !parts.is_empty() {
                    contents.push(json!({ "role": "model", "parts": parts }));
                }
            }
            "tool" => {
                let id = msg.get("tool_call_id").and_then(Value::as_str).unwrap_or("");
                let name = msg
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| tool_names_by_id.get(id).cloned())
                    .unwrap_or_else(|| "tool".to_string());
                let text = content_to_text(&msg["content"]);
                contents.push(json!({
                    "role": "user",
                    "parts": [{
                        "functionResponse": {
                            "name": name,
                            "response": { "result": text }
                        }
                    }]
                }));
            }
            _ => {
                let text = content_to_text(&msg["content"]);
                contents.push(json!({
                    "role": "user",
                    "parts": [{ "text": text }]
                }));
            }
        }
    }

    let system = if system_parts.is_empty() {
        None
    } else {
        Some(json!({ "parts": system_parts }))
    };
    (system, contents)
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn stream_gemini_chat(
    http: &reqwest::Client,
    cfg: &Endpoint,
    model: &str,
    _reasoning_effort: Option<&str>,
    messages: Vec<Value>,
    tools: Option<&[Value]>,
    timeout_secs: Option<u64>,
    delta_sink: &dyn super::super::DeltaSink,
    started_at: Instant,
) -> Result<(ChatCompletionTurn, Option<u64>), String> {
    let clean_base = cfg.base_url.trim().trim_end_matches('/');
    let collaboration = timeout_secs.is_none();
    let http = if collaboration {
        super::super::collaboration_http_client()
    } else {
        http
    };
    let clean_model = model.strip_prefix("models/").unwrap_or(model);
    let url = format!("{clean_base}/models/{clean_model}:streamGenerateContent?alt=sse");

    let (system_instruction, contents) = convert_messages_to_gemini(&messages);
    let mut payload = serde_json::Map::new();
    payload.insert("contents".into(), json!(contents));
    if let Some(sys) = system_instruction {
        payload.insert("systemInstruction".into(), sys);
    }
    if let Some(t) = tools.filter(|t| !t.is_empty()) {
        let decls: Vec<Value> = t
            .iter()
            .filter_map(|item| {
                let func = item.get("function").unwrap_or(item);
                let name = func.get("name").and_then(Value::as_str)?;
                let description = func.get("description").and_then(Value::as_str).unwrap_or("");
                let mut decl = serde_json::Map::new();
                decl.insert("name".into(), json!(name));
                decl.insert("description".into(), json!(description));
                if let Some(params) = func.get("parameters") {
                    decl.insert("parameters".into(), sanitize_gemini_schema(params));
                }
                Some(Value::Object(decl))
            })
            .collect();
        if !decls.is_empty() {
            payload.insert("tools".into(), json!([{ "functionDeclarations": decls }]));
        }
    }

    delta_sink.request(&payload);
    let mut req = http
        .post(&url)
        .header(reqwest::header::USER_AGENT, super::request_user_agent(delta_sink))
        .json(&Value::Object(payload));
    if let Some(timeout_secs) = timeout_secs {
        req = req.timeout(Duration::from_secs(timeout_secs));
    }
    if !cfg.token.trim().is_empty() {
        req = req.header("x-goog-api-key", cfg.token.trim());
    }
    let sent = if collaboration {
        tokio::time::timeout(crate::commands::herdr::COLLABORATION_IDLE_LIMIT, req.send())
            .await
            .map_err(|_| "Gemini 连续 20 分钟未收到响应头；请求可能已送达，未自动重试".to_string())?
    } else {
        req.send().await
    };
    let mut resp = sent.map_err(|err| format!("连接 Gemini 模型接口失败: {err}"))?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let err_msg = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
            .unwrap_or(body);
        return Err(format!(
            "Gemini HTTP {status} · {}",
            super::super::service_message(&err_msg, &cfg.token)
        ));
    }

    let mut pending = Vec::new();
    let mut accumulated = String::new();
    let mut tool_calls: Vec<ToolCallItem> = Vec::new();
    let mut finish_reason: Option<String> = None;
    let mut prompt_tokens: Option<usize> = None;
    let mut reported_model: Option<String> = None;
    let mut cached_tokens: Option<usize> = None;
    let mut completion_tokens: Option<usize> = None;
    let mut ttft_ms: Option<u64> = None;

    loop {
        let chunk = resp
            .chunk()
            .await
            .map_err(|err| format!("读取 Gemini 流失败: {err}"))?;
        let bytes = chunk.as_deref().unwrap_or(b"\n");
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            pending.extend_from_slice(part);
            if !part.ends_with(b"\n") {
                continue;
            }
            let data = std::str::from_utf8(&pending)
                .ok()
                .and_then(|line| line.trim().strip_prefix("data:"))
                .map(str::trim);
            if let Some(json_str) = data.filter(|s| !s.is_empty() && *s != "[DONE]") {
                if let Ok(ev) = serde_json::from_str::<Value>(json_str) {
                    if let Some(err) = ev.get("error").filter(|e| !e.is_null()) {
                        let msg = err["message"].as_str().unwrap_or("Gemini 流返回错误");
                        return Err(format!(
                            "Gemini 模型流失败：{}；未自动重试",
                            super::super::service_message(msg, &cfg.token)
                        ));
                    }
                    if let Some(model) = ev["modelVersion"].as_str().filter(|s| !s.is_empty()) { reported_model = Some(model.to_owned()); }
                    let u = &ev["usageMetadata"];
                    if let Some(n) = u["promptTokenCount"].as_u64().and_then(|n| usize::try_from(n).ok()) {
                        prompt_tokens = Some(n);
                    }
                    if let Some(n) = u["candidatesTokenCount"].as_u64().and_then(|n| usize::try_from(n).ok()) {
                        completion_tokens = Some(n);
                    }
                    if let Some(n) = u["cachedContentTokenCount"].as_u64().and_then(|n| usize::try_from(n).ok()) {
                        cached_tokens = Some(n);
                    }
                    let cand = &ev["candidates"][0];
                    if let Some(reason) = cand["finishReason"].as_str().filter(|s| !s.is_empty()) {
                        finish_reason = Some(reason.to_lowercase());
                    }
                    if let Some(parts) = cand["content"]["parts"].as_array() {
                        for p in parts {
                            if let Some(fc) = p.get("functionCall") {
                                if ttft_ms.is_none() {
                                    ttft_ms = Some(started_at.elapsed().as_millis() as u64);
                                }
                                let name = fc["name"].as_str().unwrap_or("tool").to_string();
                                let args = fc
                                    .get("args")
                                    .map(|v| v.to_string())
                                    .unwrap_or_else(|| "{}".to_string());
                                let id = format!("gemini_call_{}", tool_calls.len());
                                tool_calls.push(ToolCallItem { id, name, arguments: args });
                            } else if let Some(text) = p.get("text").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                                if ttft_ms.is_none() {
                                    ttft_ms = Some(started_at.elapsed().as_millis() as u64);
                                }
                                if p.get("thought").and_then(Value::as_bool).unwrap_or(false) {
                                    delta_sink.emit_thinking(text).await;
                                } else {
                                    accumulated.push_str(text);
                                    delta_sink.emit(text, &accumulated).await;
                                }
                            }
                        }
                    }
                }
            }
            pending.clear();
        }
        if chunk.is_none() {
            break;
        }
    }

    Ok((
        ChatCompletionTurn {
            content: accumulated,
            reasoning_content: String::new(),
            tool_calls,
            finish_reason,
            prompt_tokens,
            cached_tokens,
            completion_tokens,
            reported_cost: None,
            model: clean_model.to_string(),
            reported_model,
        },
        ttft_ms,
    ))
}

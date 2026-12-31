//! mirage tool contribution. Registered by the shared compiled host.
use super::*;

async fn handle_mirage_search(backend: &Backend, args: Value) -> Result<Value, ToolError> {
    let query = opt_str(&args, "query")
        .ok_or_else(|| ToolError::Execution("mirage_search 缺少 query 参数".into()))?;
    let scope = opt_str(&args, "scope");
    let category = opt_str(&args, "category");
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map(|n| n.clamp(1, 50) as usize)
        .unwrap_or(10);
    let hits = if let Some(native) = &backend.native {
        let memory = backend.state().mirage_state.read().await;
        crate::plugins::mirage::recall_for_target(
            &memory, &native.agent, &query, scope.as_deref(), category.as_deref(), limit,
        )
    } else {
        crate::plugins::mirage::search_from_disk(
            &backend.config_path(), &query, scope.as_deref(), category.as_deref(), limit,
        )
    };
    Ok(json!({
        "ok": true,
        "query": query,
        "count": hits.len(),
        "hits": hits,
    }))
}

pub(super) const TOOLS: &[RegisteredTool] = &[
    RegisteredTool {
        name: "mirage_search", plugin: "mirage", native_only: false, project: false,
        schema: || json!({
            "name": "mirage_search",
            "description": "在 Mirage 长期记忆中执行本地零依赖混合检索（中英文混合分词 + BM25 + 时间衰减 + 置顶/置信度加权），返回排序后的记忆命中列表。",
            "inputSchema": {
                "type": "object",
                "required": ["query"],
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "检索关键词或自然语言问题"
                    },
                    "scope": {
                        "type": "string",
                        "description": "可选作用域过滤（如 global / stella / codex / claude）"
                    },
                    "category": {
                        "type": "string",
                        "description": "可选分类过滤"
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 50,
                        "description": "返回最大条数（默认 10）"
                    }
                },
                "additionalProperties": false
            }
        }),
        enabled: |cfg| crate::plugins::mirage::is_enabled_for_target(cfg, "native"),
        confirmation: |_| false,
        dispatch: |backend, args, _sid| Box::pin(handle_mirage_search(backend, args)),
    },
];

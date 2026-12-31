//! Tools executed by Stella during `stella_ask_brain` in work mode.
//! Includes read-only inspection, safe local file writing/editing, Herdr agent
//! session communication, and memory management, while enforcing sensitive-file
//! and system-path protections.

mod guide;
mod discovery;
pub(crate) use discovery::{KnownProject, ToolContext};
use discovery::{normalize_path_key, Discovery};
mod status;

use crate::commands::transcripts;
use crate::models::{AppState, HerdrConversationDetail};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use tauri::AppHandle;
use tokio::process::Command;

const MAX_DIR_ENTRIES: usize = 200;
const MAX_READ_LINES: usize = 300;
const MAX_TOOL_OUTPUT_CHARS: usize = 20_000;
const MAX_DIFF_CHARS: usize = 16_000;
const EXACT_LINE_COUNT_THRESHOLD: u64 = 8 * 1024 * 1024;

const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".nuxt",
    ".venv",
    "venv",
    "__pycache__",
    ".cache",
    ".turbo",
    ".parcel-cache",
    "out",
    "coverage",
    ".svelte-kit",
];

const BLOCKED_PATH_SEGMENTS: &[&str] = &[
    ".ssh",
    ".aws",
    ".gnupg",
    ".kube",
    ".docker",
    "windows",
    "system32",
    "syswow64",
    "programdata",
    "keychain",
    "keychains",
    "vault",
];

const BLOCKED_EXACT_NAMES: &[&str] = &[
    ".env",
    ".npmrc",
    ".netrc",
    ".pypirc",
    ".git-credentials",
    "id_rsa",
    "id_dsa",
    "id_ed25519",
    "id_ecdsa",
    "authorized_keys",
    "known_hosts",
    "kubeconfig",
    "cookies",
    "login data",
    "web data",
    "shadow",
    "passwd",
];

const BLOCKED_EXTENSIONS: &[&str] = &[
    "env", "pem", "key", "p12", "pfx", "ppk", "jks", "kdbx", "p8", "ovpn", "lnk",
];

const CODE_EXTENSIONS: &[&str] = &[
    "rs", "js", "mjs", "cjs", "ts", "tsx", "jsx", "py", "go", "java", "kt", "c", "cc", "cpp", "h",
    "hpp", "cs", "rb", "php", "swift", "scala", "vue", "svelte", "html", "css", "scss", "less",
    "md", "mdx", "sql", "sh", "ps1", "bat", "cmd", "gd", "lua", "zig", "ex", "exs",
];

const SENSITIVE_NAME_SUBSTRINGS: &[&str] = &[
    "credential",
    "secret",
    "passwd",
    "password",
    "private_key",
    "private-key",
    "service_account",
    "service-account",
    "serviceaccount",
    "api_key",
    "api-key",
    "apikey",
    "access_token",
    "access-token",
    "refresh_token",
    "refresh-token",
    "bearer_token",
    "keystore",
];

pub fn definitions() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "query_astrism_guide",
                "description": "按需查阅随当前 Astrism 构建发布的只读产品介绍、界面操作、项目群聊、Agent/插件架构、连接、审批与超时指南；不代表本机实时状态。search 返回最多两节，list 列目录，read 按主题编号读取。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": {"type":"string","enum":["list","search","read"]},
                        "query": {"type":"string","description":"search 用的关键词或简短中文问题"},
                        "topic": {"type":"string","description":"read 用的主题编号（从 list/search 获得）"}
                    },
                    "required":["action"],
                    "additionalProperties":false
                }
            }
        }),
        json!({
            "type":"function",
            "function":{
                "name":"recall_memory",
                "description":"在 Stella 可见的长期记忆中按关键词查找相关片段（最多三条）；仅在稳定上下文或索引不足时用，不读项目文件或 Agent 历史。",
                "parameters":{
                    "type":"object",
                    "properties":{
                        "query":{"type":"string","description":"明确关键词或简短问题"},
                        "limit":{"type":"integer","description":"最多三条，默认三条"}
                    },
                    "required":["query"],
                    "additionalProperties":false
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "list_projects",
                "description": "查看已知项目。默认 current；未绑定项目时返回空结果，可按名称或路径 search，或主动指定 all 列出全部项目。已知目标路径时直接使用其它工具。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "scope": {"type":"string","enum":["all","search","current"],"description":"all 列出全部已知项目，search 按 query 搜索，current 仅查当前项目（无绑定时为空）"},
                        "query": {"type":"string","description":"search 的项目文件夹名称或路径关键词"},
                        "include_history": {"type":"boolean","description":"是否包含旧会话历史项目，默认 false"},
                        "include_git_branch": {"type":"boolean","description":"是否探测 Git 分支信息，最多检查五个返回项目，默认 false"},
                        "offset": {"type":"integer","minimum":0,"description":"继续翻页时传上页 next_offset。"}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "list_directory",
                "description": "只读列出指定本地目录的文件和子目录（自动跳过 node_modules/.git/target 等重目录及敏感文件）。不可扫描磁盘根目录。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "要查看的本地目录绝对路径。" },
                        "max_depth": { "type":"integer", "minimum":1, "description":"遍历深度，默认 1。" },
                        "offset": { "type":"integer", "minimum":0, "description":"继续读取时传上页 next_offset。" },
                        "include_hidden": { "type": "boolean", "description": "是否显示普通隐藏文件（敏感文件始终屏蔽），默认 false。" }
                    },
                    "required": ["path"]
                }
            }
        }),
        super::super::aureole_agent::hashline_read_definition(),
        json!({
            "type": "function",
            "function": {
                "name": "search_files",
                "description": "在指定项目目录中只读搜索文本内容，返回匹配的相对路径、行号与代码片段。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "搜索根目录的绝对路径。" },
                        "query": { "type": "string", "description": "要搜索的文本关键词。" },
                        "case_sensitive": { "type": "boolean", "description": "是否区分大小写，默认 false。" },
                        "file_ext": { "type": "string", "description": "可选，仅搜索指定扩展名（如 rs、js、md、json，不带点）。" },
                        "offset": { "type":"integer", "minimum":0, "description":"继续搜索时传上页 next_offset。" },
                        "max_results": { "type":"integer", "minimum":1, "description":"每页期望条数，默认 40，按输出空间分页。" }
                    },
                    "required": ["path", "query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "git_inspect",
                "description": "对本地 Git 仓库执行只读检查（status、log、branches、diff_stat、diff）。严禁任何修改操作。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Git 仓库所在目录的绝对路径。" },
                        "action": {
                            "type": "string",
                            "enum": ["status", "log", "branches", "diff_stat", "diff"],
                            "description": "只读检查动作。"
                        },
                        "limit": { "type": "integer", "description": "仅 action=log 时有效，返回提交条数（正整数），默认 10。" },
                        "target_ref": { "type": "string", "description": "可选，diff_stat/diff 对比目标（如 HEAD~1 或 main）。" },
                        "offset": { "type": "integer", "minimum": 0, "description": "继续翻页读取较长 Git 输出时传上页 next_offset（字符偏移）。" }
                    },
                    "required": ["path", "action"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "read_project_lumen",
                "description": "按需只读读取指定项目的 Lumen 活态状态摘要（Git 变更、需求进度、文件轨迹、工作上下文）。仅在需要了解该项目状态时调用，默认不会自动注入。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "项目目录的绝对路径；省略时使用当前绑定项目。" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "inspect_lsp",
                "description": "检查项目实际的 LSP 配置、已安装/缺失的服务器与路径。可选 probe_extension 实际启动对应语言服务器并做 initialize 握手；不修改配置，不必搜索 Astrism 源码来诊断 LSP。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type":"string","description":"项目目录绝对路径，省略使用当前项目"},
                        "probe_extension": {"type":"string","description":"可选：需要真实握手验证的源码后缀，例如 rs、ts、py"}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "list_sessions",
                "description": "只读查看近期面板会话，适用于查找 Agent 会话和历史对话。按 Agent 或项目筛选，默认不扫描历史。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "agent": { "type": "string", "description": "可选，按 Agent 过滤（claude/codex/antigravity/pi/omp/dsh）。" },
                        "project": { "type": "string", "description": "可选，按项目路径关键词过滤；已绑定当前项目时默认仅该目录。" },
                        "include_history": {"type":"boolean","description":"是否包含匹配的已有历史索引，默认 false；不会遍历全部本地 transcript"},
                        "offset": { "type": "integer", "minimum": 0, "description": "继续翻页时传上页 next_offset。" },
                        "limit": { "type": "integer", "minimum": 1, "description": "每页期望返回数量，默认 20，按输出空间分页。" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "query_agent_status",
                "description": "直接查询现有 Agent 实时状态：Herdr Agent 自报、面板轮次/待审批、ACP 保活、Galaxia 群聊/星图调度；不读取聊天内容、不启动或询问 Agent。unknown 表示无法确认，不能推断空闲。项目按完整工作目录精确匹配。",
                "parameters": {
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {
                        "kind": {"type":"string","enum":["all","panel_session","terminal","swarm_member","swarm_chief","galaxia_run","galaxia_step"],"description":"按状态来源过滤，默认 all。不同来源不是同一会话。"},
                        "agent": {"type":"string","description":"可选 Agent 类型/别名（例如 codex、claude、aureole、antigravity）。"},
                        "project": {"type":"string","description":"可选完整且精确的项目/工作树目录，不是名称或子串。"},
                        "session_id": {"type":"string","description":"可选面板会话 ID、Aureole 会话 ID、Herdr 终端地址或明确的 Galaxia 步骤 ID。"},
                        "room_id": {"type":"string","description":"可选 Galaxia 群聊房间 ID，仅查询该房间。"},
                        "member_id": {"type":"string","description":"可选精确 Galaxia 成员 ID，建议配合 room_id。"},
                        "limit": {"type":"integer","minimum":1,"maximum":50,"description":"最多返回多少条，默认 20，待用户处理和活动任务优先。"}
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "read_session",
                "description": "只读查看指定 Agent 会话的最近对话（可使用 list_sessions 返回的 session_id 或 panel_managed_id，也可提供历史记录 path）。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "会话 transcript 文件路径。" },
                        "session_id": { "type": "string", "description": "或会话 session_id。" },
                        "last_turns": { "type": "integer", "description": "查看最近几轮对话（1-20），默认 8。" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "inspect_hub_state",
                "description": "只读查看面板任务、定时、Galaxia/群聊等状态，默认返回计数摘要，不列出所有项目或记忆；需要详情时指定分区。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "section": {
                            "type": "string",
                            "enum": ["summary", "all", "missions", "schedules", "swarms", "memories"],
                            "description": "要查看的分区，默认 summary；all 仅明确请求综合详情时使用。"
                        }
                    }
                }
            }
        }),
        super::super::aureole_agent::hashline_write_definition(),
        json!({
            "type": "function",
            "function": {
                "name": "run_command",
                "description": "复用 Aureole 命令执行层在本机运行非交互式命令（支持 Aureole 的 program + args 数组直跑无 shell，也兼容 command 字符串），输出较长时返回 output_id 可配合 read_command_output 分页读取。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "program": { "type": "string", "description": "推荐：直接执行的程序名（不经 shell），与 args 配合使用。" },
                        "args": { "type": "array", "items": { "type": "string" }, "description": "推荐：传给 program 的参数数组。" },
                        "command": { "type": "string", "description": "shell 命令行字符串（Windows 使用 PowerShell，查找程序用 Get-Command 或 where.exe；未传 program 时生效）。" },
                        "cwd": { "type": "string", "description": "可选，工作目录绝对路径；省略使用当前项目，无项目时使用应用工作目录。" },
                        "timeout_secs": { "type": "integer", "minimum": 1, "maximum": 180, "description": "可选，超时秒数，默认 60，最大 180。" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "read_command_output",
                "description": "分页继续读取 run_command 截断输出（stdout/stderr），复用 Aureole 分页缓冲。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "output_id": { "type": "string" },
                        "stream": { "type": "string", "enum": ["stdout", "stderr"] },
                        "offset": { "type": "integer", "minimum": 0 },
                        "max_bytes": { "type": "integer", "minimum": 1 }
                    },
                    "required": ["output_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "send_to_session",
                "description": "向已有 Herdr Agent 会话发送消息并获取回复（先用 list_sessions 获取 session_id）。对话内容会直接同步到该会话窗口。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "session_id": { "type": "string", "description": "目标会话 ID（来自 list_sessions，如 chat-...）。" },
                        "message": { "type": "string", "description": "要发送给该 Agent 会话的消息内容。" },
                        "model": { "type": "string", "description": "可选，覆盖该轮使用的模型。" },
                        "thinking": { "type": "string", "description": "可选，覆盖该轮使用的思考等级。" }
                    },
                    "required": ["session_id", "message"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "create_agent_session",
                "description": "新建一个 Herdr Agent 会话并立即发送首条消息，返回 session_id 与 Agent 回复。可用于直接委派单个 Agent 执行任务并与之对话。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "agent": { "type": "string", "description": "Agent 标识，如 native（Aureole）、codex、claude、pi、omp、dsh。" },
                        "cwd": { "type": "string", "description": "项目目录的本地绝对路径；省略时使用当前绑定项目。" },
                        "message": { "type": "string", "description": "发送给新会话的首条指令或消息。" },
                        "title": { "type": "string", "description": "可选，会话标题。" },
                        "model": { "type": "string", "description": "可选，指定模型 ID。" },
                        "thinking": { "type": "string", "description": "可选，指定思考等级。" }
                    },
                    "required": ["agent", "message"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "manage_memory",
                "description": "管理 Stella 长期记忆：新增（add）、删除单条（delete）或清空全部记忆（clear），同步更新 MEMORY.md 与 Mirage。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["add", "delete", "clear"], "description": "操作类型。" },
                        "tag": { "type": "string", "description": "add 时的标签，如 偏好/项目/约束。" },
                        "content": { "type": "string", "description": "add 时的记忆内容。" },
                        "pinned": { "type": "boolean", "description": "add 时是否置顶，默认 false。" },
                        "id": { "type": "string", "description": "delete 时的记忆 ID。" }
                    },
                    "required": ["action"]
                }
            }
        }),
    ]
}

pub fn describe_call(name: &str, args_json: &str) -> (String, String) {
    let args: Value = serde_json::from_str(args_json).unwrap_or_else(|_| json!({}));
    let str_arg = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").trim();
    match name {
        "query_astrism_guide" => {
            let detail = match str_arg("action") {
                "read" => str_arg("topic"),
                "search" => str_arg("query"),
                _ => "主题目录",
            };
            ("查阅 Astrism 指南".into(), truncate_chars(detail, 48))
        }
        "recall_memory" => ("查阅相关记忆".into(),truncate_chars(str_arg("query"),48)),
        "list_projects" => {
            let summary = match str_arg("scope") {
                "all" => "明确请求的项目清单".to_string(),
                "search" => format!("查找 {}", truncate_chars(str_arg("query"), 60)),
                _ if !str_arg("query").is_empty() => format!("查找 {}", truncate_chars(str_arg("query"), 60)),
                _ => "仅当前绑定项目".into(),
            };
            ("查找项目".into(), summary)
        }
        "list_directory" => {
            let p = str_arg("path");
            ("浏览目录".to_string(), compact_path_label(p))
        }
        "read_file" => {
            let p = str_arg("path");
            let s = args.get("start_line").and_then(Value::as_u64);
            let e = args.get("end_line").and_then(Value::as_u64);
            let range = match (s, e) {
                (Some(a), Some(b)) => format!(" (L{a}-L{b})"),
                (Some(a), None) => format!(" (L{a}+)"),
                _ => String::new(),
            };
            (
                "读取文件".to_string(),
                format!("{}{}", compact_path_label(p), range),
            )
        }
        "search_files" => {
            let q = str_arg("query");
            let p = str_arg("path");
            (
                "搜索代码".to_string(),
                format!("\"{}\" · {}", truncate_chars(q, 32), compact_path_label(p)),
            )
        }
        "git_inspect" => {
            let action = str_arg("action");
            let p = str_arg("path");
            (
                "Git 检查".to_string(),
                format!("{action} · {}", compact_path_label(p)),
            )
        }
        "read_project_lumen" => {
            let p = str_arg("path");
            (
                "读取项目 Lumen".to_string(),
                if p.is_empty() { "当前绑定项目".to_string() } else { compact_path_label(p) },
            )
        }
        "inspect_lsp" => {
            let path = str_arg("path");
            let probe = str_arg("probe_extension");
            ("检查 LSP".into(), format!("{}{}", if path.is_empty() { "当前项目".into() } else { compact_path_label(path) },
                if probe.is_empty() { "".into() } else { format!(" · {probe}") }))
        }
        "list_sessions" => {
            let agent = str_arg("agent");
            let project = str_arg("project");
            let mut parts = Vec::new();
            if !agent.is_empty() {
                parts.push(format!("agent={agent}"));
            }
            if !project.is_empty() {
                parts.push(compact_path_label(project));
            }
            let summary = if parts.is_empty() {
                "近期 Agent 会话".to_string()
            } else {
                parts.join(" · ")
            };
            ("查看会话".to_string(), summary)
        }
        "query_agent_status" => {
            let target = [str_arg("agent"),str_arg("session_id"),str_arg("room_id"),str_arg("member_id")]
                .into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            ("查询 Agent 实时状态".into(), if target.is_empty() {
                "只读运行状态，不向 Agent 发消息".into()
            } else { truncate_chars(&target,48) })
        }
        "read_session" => {
            let sid = str_arg("session_id");
            let p = str_arg("path");
            let target = if !sid.is_empty() {
                truncate_chars(sid, 28)
            } else {
                compact_path_label(p)
            };
            ("阅读会话记录".to_string(), target)
        }
        "inspect_hub_state" => {
            let sec = str_arg("section");
            let label = match sec {
                "missions" => "派发任务记录",
                "schedules" => "定时任务",
                "swarms" => "群聊与 Galaxia 协作",
                "memories" => "长期记忆",
                "all" => "任务 / 定时 / 群聊与协作 / 记忆",
                _ => "面板状态摘要",
            };
            ("查看面板状态".to_string(), label.to_string())
        }
        "write_file" => {
            let p = str_arg("path");
            let mode = str_arg("mode");
            (
                match mode {
                    "create" => "创建文件",
                    "append" => "追加文件",
                    "edit" => "编辑文件",
                    _ => "写入文件",
                }
                .to_string(),
                compact_path_label(p),
            )
        }
        "run_command" => {
            let cmd = str_arg("program");
            let label = if !cmd.is_empty() { cmd } else { str_arg("command") };
            ("执行命令".to_string(), truncate_chars(label, 56))
        }
        "read_command_output" => {
            let oid = str_arg("output_id");
            ("读取命令分页输出".to_string(), truncate_chars(oid, 40))
        }
        "send_to_session" => {
            let sid = str_arg("session_id");
            let msg = str_arg("message");
            (
                "向会话发消息".to_string(),
                format!("{} · {}", truncate_chars(sid, 20), truncate_chars(msg, 36)),
            )
        }
        "create_agent_session" => {
            let agent = str_arg("agent");
            let msg = str_arg("message");
            (
                format!("新建 {} 会话", if agent.is_empty() { "Agent" } else { agent }),
                truncate_chars(msg, 44),
            )
        }
        "manage_memory" => {
            let action = str_arg("action");
            let label = match action {
                "add" => "写入记忆",
                "delete" => "删除记忆",
                "clear" => "清空记忆",
                _ => "管理记忆",
            };
            let detail = match action {
                "add" => truncate_chars(str_arg("content"), 40),
                "delete" => truncate_chars(str_arg("id"), 28),
                "clear" => "清空全部长期记忆".to_string(),
                _ => action.to_string(),
            };
            (label.to_string(), detail)
        }
        other => (other.to_string(), truncate_chars(args_json, 48)),
    }
}


pub async fn execute(
    state: &AppState,
    name: &str,
    args_json: &str,
) -> Result<(String, String), String> {
    execute_scoped(state, None, name, args_json, &ToolContext::default()).await
}

pub(crate) async fn execute_scoped(
    state: &AppState,
    app: Option<&AppHandle>,
    name: &str,
    args_json: &str,
    context: &ToolContext<'_>,
) -> Result<(String, String), String> {
    let args: Value = if args_json.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(args_json).map_err(|err| format!("工具参数 JSON 解析失败: {err}"))?
    };

    match name {
        "query_astrism_guide" => guide::query(&args),
        "recall_memory" => exec_recall_memory(state,&args).await,
        "list_projects" => exec_list_projects(state, &args, context).await,
        "list_directory" => exec_list_directory(&args).await,
        "read_file" => exec_read_file(&args, context).await,
        "search_files" => exec_search_files(&args).await,
        "git_inspect" => exec_git_inspect(&args).await,
        "read_project_lumen" => exec_read_project_lumen(state, &args, context).await,
        "inspect_lsp" => {
            let path = args["path"].as_str().filter(|p| !p.trim().is_empty()).or(context.cwd)
                .ok_or("请指定需要检查 LSP 的项目目录")?;
            let root = validate_safe_path(path, false, true)?;
            let probe = args["probe_extension"].as_str().map(str::to_owned);
            let report = super::super::aureole_agent::lsp::inspect_status(state, root, probe).await?;
            Ok((report.to_string(), "已读取实际 LSP 状态".into()))
        }
        "list_sessions" => exec_list_sessions(state, &args, context).await,
        "query_agent_status" => status::query(state, &args).await,
        "read_session" => exec_read_session(state, &args).await,
        "inspect_hub_state" => exec_inspect_hub_state(state, &args).await,
        "write_file" => exec_write_file(state, app, &args, context).await,
        "run_command" => exec_run_command(&args, context).await,
        "read_command_output" => exec_read_command_output(&args),
        "read_skill" => {
            let out = super::super::aureole_agent::read_skill_shared(&args)?;
            let name = args["name"].as_str().unwrap_or("");
            Ok((out, format!("阅读技能 {name}")))
        }
        "lsp_query" => {
            let cwd = context.cwd.ok_or("lsp_query 需要当前项目目录")?;
            let out = super::super::aureole_agent::lsp_query_shared(state, cwd, args).await?;
            Ok((out, "Aureole LSP 查询".to_string()))
        }
        "send_to_session" => exec_send_to_session(state, app, &args).await,
        "create_agent_session" => exec_create_agent_session(state, app, &args, context).await,
        "manage_memory" => exec_manage_memory(state, &args).await,
        _ => Err(format!("未知工具: {name}")),
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((idx, _)) => format!("{}…", &text[..idx]),
        None => text.to_string(),
    }
}

fn json_escaped_chars_len(text: &str) -> usize {
    serde_json::to_string(text)
        .map(|s| s.chars().count().saturating_sub(2))
        .unwrap_or(0)
}

fn truncate_string_to_json_budget(
    text: &str,
    max_raw_chars: usize,
    max_encoded_chars: usize,
) -> (String, bool) {
    if text.chars().count() <= max_raw_chars && json_escaped_chars_len(text) <= max_encoded_chars {
        return (text.to_string(), false);
    }
    if max_raw_chars == 0 || max_encoded_chars == 0 {
        return (String::new(), true);
    }
    let char_offsets: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let total_chars = char_offsets.len();
    let max_prefix = total_chars.min(max_raw_chars.saturating_sub(1));
    let mut lo = 0usize;
    let mut hi = max_prefix;
    let mut best = String::new();
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let end = if mid < total_chars {
            char_offsets[mid]
        } else {
            text.len()
        };
        let candidate = format!("{}…", &text[..end]);
        if candidate.chars().count() <= max_raw_chars
            && json_escaped_chars_len(&candidate) <= max_encoded_chars
        {
            best = candidate;
            lo = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            hi = mid - 1;
        }
    }
    (best, true)
}

fn shrink_object_strings_to_budget(
    obj: &mut serde_json::Map<String, Value>,
    skip_keys: &[&str],
    max_chars: usize,
) {
    loop {
        let current_len = serde_json::to_string_pretty(&Value::Object(obj.clone()))
            .unwrap_or_default()
            .chars()
            .count();
        if current_len <= max_chars {
            break;
        }
        let excess = current_len - max_chars;
        let longest_key = obj
            .iter()
            .filter(|(k, v)| !skip_keys.contains(&k.as_str()) && v.is_string())
            .max_by_key(|(_, v)| v.as_str().map(json_escaped_chars_len).unwrap_or(0))
            .map(|(k, _)| k.clone());
        let Some(key) = longest_key else {
            break;
        };
        let val = obj
            .get(&key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if val.is_empty() {
            break;
        }
        let encoded_len = json_escaped_chars_len(&val);
        let target_encoded = encoded_len.saturating_sub(excess.max(1));
        let (shorter, _) = truncate_string_to_json_budget(&val, usize::MAX, target_encoded);
        if shorter == val {
            obj.insert(key, Value::String(String::new()));
        } else {
            obj.insert(key, Value::String(shorter));
        }
    }
}

/// Serialize a structured JSON object containing a list field within `max_chars`.
/// Shrinks the list (preserving prefix, or suffix when `keep_from_end` is true) before
/// serializing so the output is always valid JSON, within `max_chars`, and reports
/// `"truncated": true` whenever any item was omitted due to either an upstream cap
/// (`initially_truncated`) or the character budget.
fn serialize_bounded_json_list(
    mut base: serde_json::Map<String, Value>,
    list_key: &str,
    count_key: Option<&str>,
    items: &[Value],
    initially_truncated: bool,
    keep_from_end: bool,
    max_chars: usize,
) -> (String, usize, bool) {
    let build = |base: &serde_json::Map<String, Value>, count: usize, truncated: bool| -> String {
        let mut obj = base.clone();
        if let Some(ck) = count_key {
            obj.insert(ck.to_string(), json!(count));
        }
        if let Some(offset) = base.get("offset").and_then(Value::as_u64) {
            if truncated && count != 0 {
                obj.insert("next_offset".into(), json!(offset.saturating_add(count as u64)));
            }
        }
        obj.insert("truncated".to_string(), json!(truncated));
        let slice = if keep_from_end {
            &items[items.len().saturating_sub(count)..]
        } else {
            &items[..count]
        };
        obj.insert(list_key.to_string(), json!(slice));
        serde_json::to_string_pretty(&Value::Object(obj)).unwrap_or_default()
    };

    let full_out = build(&base, items.len(), initially_truncated);
    if full_out.chars().count() <= max_chars {
        return (full_out, items.len(), initially_truncated);
    }

    if items.is_empty() {
        base.insert("truncated".to_string(), json!(true));
        if let Some(ck) = count_key {
            base.insert(ck.to_string(), json!(0));
        }
        base.insert(list_key.to_string(), json!([]));
        shrink_object_strings_to_budget(&mut base, &["truncated", list_key], max_chars);
        let out = serde_json::to_string_pretty(&Value::Object(base)).unwrap_or_default();
        return (out, 0, true);
    }

    let mut lo = 0usize;
    let mut hi = items.len().saturating_sub(1);
    let mut best_count = 0usize;
    let mut best_out: Option<String> = None;

    while lo <= hi {
        let mid = (lo + hi) / 2;
        let candidate = build(&base, mid, true);
        if candidate.chars().count() <= max_chars {
            best_count = mid;
            best_out = Some(candidate);
            lo = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            hi = mid - 1;
        }
    }

    if let Some(out) = best_out {
        return (out, best_count, true);
    }

    base.insert("truncated".to_string(), json!(true));
    if let Some(ck) = count_key {
        base.insert(ck.to_string(), json!(0));
    }
    base.insert(list_key.to_string(), json!([]));
    shrink_object_strings_to_budget(&mut base, &["truncated", list_key], max_chars);
    let out = serde_json::to_string_pretty(&Value::Object(base)).unwrap_or_default();
    (out, 0, true)
}

fn serialize_bounded_json_sections(
    mut obj: serde_json::Map<String, Value>,
    section_keys: &[&str],
    initially_truncated: bool,
    max_chars: usize,
) -> (String, bool) {
    obj.insert("truncated".to_string(), json!(initially_truncated));
    let full_out = serde_json::to_string_pretty(&Value::Object(obj.clone())).unwrap_or_default();
    if full_out.chars().count() <= max_chars {
        return (full_out, initially_truncated);
    }

    obj.insert("truncated".to_string(), json!(true));
    loop {
        let out = serde_json::to_string_pretty(&Value::Object(obj.clone())).unwrap_or_default();
        if out.chars().count() <= max_chars {
            return (out, true);
        }
        let target_key = section_keys
            .iter()
            .filter_map(|key| {
                let arr = obj.get(*key)?.as_array()?;
                if arr.is_empty() {
                    return None;
                }
                let size = serde_json::to_string(arr).map(|s| s.len()).unwrap_or(0);
                Some((*key, size))
            })
            .max_by_key(|(_, size)| *size)
            .map(|(k, _)| k);
        let Some(key) = target_key else {
            shrink_object_strings_to_budget(&mut obj, &["truncated"], max_chars);
            let out = serde_json::to_string_pretty(&Value::Object(obj)).unwrap_or_default();
            return (out, true);
        };
        if let Some(arr) = obj.get_mut(key).and_then(Value::as_array_mut) {
            arr.pop();
        }
    }
}

fn compact_path_label(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "(未指定路径)".to_string();
    }
    let norm = trimmed.replace('\\', "/");
    let parts: Vec<&str> = norm.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() <= 3 {
        trimmed.to_string()
    } else {
        format!("…/{}", parts[parts.len() - 2..].join("/"))
    }
}


fn display_clean_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(target_os = "windows")]
    {
        raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_string()
    }
    #[cfg(not(target_os = "windows"))]
    {
        raw.into_owned()
    }
}

pub(crate) fn is_drive_or_fs_root(path: &Path) -> bool {
    let mut normal_count = 0usize;
    for comp in path.components() {
        if matches!(comp, Component::Normal(_)) {
            normal_count += 1;
        }
    }
    normal_count == 0
}

pub(crate) fn is_sensitive_filename(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }
    if BLOCKED_EXACT_NAMES.contains(&lower.as_str()) {
        return true;
    }
    if lower.starts_with(".env.") || lower.starts_with("id_rsa") || lower.starts_with("id_ed25519")
    {
        return true;
    }
    if let Some((_, ext)) = lower.rsplit_once('.') {
        if BLOCKED_EXTENSIONS.contains(&ext) {
            return true;
        }
        // Allow normal source code files even if named e.g. `token_parser.rs` or `secret_box.ts`.
        if CODE_EXTENSIONS.contains(&ext) {
            return false;
        }
    }
    SENSITIVE_NAME_SUBSTRINGS
        .iter()
        .any(|needle| lower.contains(needle))
}

pub(crate) fn validate_safe_path(raw: &str, allow_file: bool, allow_dir: bool) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("路径不能为空".to_string());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("请提供本地绝对路径".to_string());
    }
    let canonical = fs::canonicalize(&path).map_err(|_| format!("路径不存在或无法访问: {trimmed}"))?;

    if is_drive_or_fs_root(&canonical) {
        return Err("出于安全与性能限制，不允许直接操作磁盘根目录".to_string());
    }

    for comp in canonical.components() {
        if let Component::Normal(seg) = comp {
            let lower = seg.to_string_lossy().to_ascii_lowercase();
            if BLOCKED_PATH_SEGMENTS.contains(&lower.as_str()) {
                return Err(format!("出于安全策略，禁止访问敏感或系统路径: {}", seg.to_string_lossy()));
            }
        }
    }

    let meta = fs::metadata(&canonical).map_err(|_| format!("无法读取路径属性: {trimmed}"))?;
    if meta.is_file() {
        if !allow_file {
            return Err("目标路径是文件，需要目录路径".to_string());
        }
        let fname = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        if is_sensitive_filename(fname) {
            return Err(format!("出于安全策略，禁止读取敏感文件: {fname}"));
        }
    } else if meta.is_dir() {
        if !allow_dir {
            return Err("目标路径是目录，需要文件路径".to_string());
        }
    } else {
        return Err("不支持的文件类型".to_string());
    }

    Ok(canonical)
}

pub(crate) fn is_safe_git_ref(r: &str) -> bool {
    let trimmed = r.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 128
        && !trimmed.starts_with('-')
        && !trimmed.contains("..")
        && trimmed.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '.' | '_' | '/' | '~' | '^' | ':' | '-' | '@')
        })
}

async fn run_git_readonly(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(cwd);
    for a in args {
        cmd.arg(a);
    }
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(0x0800_0000);
    }
    let output = cmd.output().await
        .map_err(|err| format!("执行 git 失败（请确认已安装 git）: {err}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim_end().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim_end().to_string();
    if !output.status.success() {
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        return Err(format!(
            "git 返回失败: {}",
            truncate_chars(&detail, 400)
        ));
    }
    Ok(stdout)
}

#[derive(Default)]
struct ProjectAgg {
    path: String,
    sources: BTreeSet<String>,
    agents: BTreeSet<String>,
    session_count: usize,
    last_active_ms: u64,
    branch: Option<String>,
}


async fn exec_recall_memory(state:&AppState,args:&Value) -> Result<(String,String),String> {
    let query=args["query"].as_str().map(str::trim).filter(|q|!q.is_empty())
        .ok_or("记忆查询需要具体关键词")?;
    if query.chars().count()>256 { return Err("记忆查询过长".into()); }
    let limit=args["limit"].as_u64().unwrap_or(3).clamp(1,3) as usize;
    let use_mirage = {
        let cfg=state.config.read().await;
        let takeover=crate::plugins::mirage::is_taking_over_stella(&cfg.plugins);
        if takeover && !crate::plugins::mirage::is_enabled_for_target(&cfg.plugins,"stella") {
            return Err("Mirage 对 Stella 的记忆已禁用".into());
        }
        takeover
    };
    let snippets:Vec<Value>=if use_mirage {
        let mirage=state.mirage_state.read().await;
        crate::plugins::mirage::stella_recall(&mirage,query,limit).into_iter().map(|hit|json!({
            "category":hit.item.category,"content":truncate_chars(&crate::plugins::mirage::strip_injected_memory_blocks(&hit.item.content),360),
            "pinned":hit.item.pinned
        })).collect()
    } else {
        let nexus=state.stella_state.read().await;
        let q=query.to_lowercase();
        let mut matches:Vec<_>=nexus.memories.iter().filter(|m|m.tag.to_lowercase().contains(&q)||m.content.to_lowercase().contains(&q)).collect();
        matches.sort_by(|a,b|b.pinned.cmp(&a.pinned).then_with(||b.created_at_ms.cmp(&a.created_at_ms)));
        matches.into_iter().take(limit).map(|m|json!({"tag":m.tag,"content":truncate_chars(&m.content,360),"pinned":m.pinned})).collect()
    };
    let count=snippets.len();
    Ok((json!({"source":if use_mirage {"Mirage"} else {"Stella"},"query":query,"matches":snippets}).to_string(),format!("匹配记忆 {count} 条")))
}

async fn exec_read_project_lumen(
    state: &AppState,
    args: &Value,
    context: &ToolContext<'_>,
) -> Result<(String, String), String> {
    let disabled = {
        let cfg = state.config.read().await;
        cfg.plugins.is_plugin_disabled(crate::plugins::lumen::PLUGIN_ID)
    };
    if disabled {
        return Err("Lumen 插件已禁用".into());
    }
    let raw_path = args
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(context.cwd)
        .ok_or("请提供项目目录路径或先绑定当前项目")?;
    let project_dir = validate_safe_path(raw_path, false, true)?;
    let dir_str = project_dir.to_string_lossy().to_string();
    let config_path = state.config_path.clone();
    let content = tokio::task::spawn_blocking(move || {
        crate::plugins::lumen::format_prompt_context(&config_path, &dir_str, 2400)
    })
    .await
    .map_err(|err| format!("读取 Lumen 状态失败: {err}"))?;
    let summary = if content.trim().is_empty() {
        "该项目暂无 Lumen 状态".to_string()
    } else {
        format!("已读取 Lumen（{} 字）", content.chars().count())
    };
    Ok((
        json!({
            "path": project_dir.to_string_lossy(),
            "lumen": content,
        })
        .to_string(),
        summary,
    ))
}

async fn exec_list_projects(state: &AppState, args: &Value, context: &ToolContext<'_>) -> Result<(String,String),String> {
    // Resolve the requested scope; an unbound current project is not all projects.
    let discovery = Discovery::parse(args, context)?;
    if discovery.name() == "current" && context.cwd.is_none() {
        return Ok((json!({"scope":"current","current_project":null,"matched_metadata":0,
            "offset":0,"returned_projects":0,"projects":[],"truncated":false}).to_string(),
            "当前未绑定项目".into()));
    }
    let panel_sessions = state.agent_sessions.read().await.clone();
    let swarm_dirs: Vec<(String,String)> = state.stella_state.read().await.swarm_rooms.iter()
        .map(|r| (r.project_dir.clone(),r.title.clone())).collect();
    let history = if discovery.scan_history() {
        tokio::task::spawn_blocking(|| transcripts::list_history_sessions(None, 250))
            .await.map_err(|err| format!("扫描历史会话失败: {err}"))?
    } else if discovery.include_history {
        // Targeted requests use only the already indexed, matching metadata;
        // never walk every agent's transcript tree to locate one project.
        transcripts::cached_history_sessions(|h| discovery.matches(&h.cwd), 100)
    } else { Vec::new() };

    let mut map: BTreeMap<String, ProjectAgg> = BTreeMap::new();
    let mut record = |raw: &str, alias: &str, source: &str, agent: Option<&str>, updated_ms: u64, branch: Option<&str>, count: bool| {
        let raw = raw.trim();
        // Match before any filesystem access. Unrelated candidate paths are
        // neither canonicalized nor returned to the model.
        if raw.is_empty() || !discovery.matches(raw) && !discovery.matches_label(alias) { return; }
        let clean = raw.to_string();
        let key = normalize_path_key(&clean);
        let entry = map.entry(key).or_insert_with(|| ProjectAgg { path:clean,..ProjectAgg::default() });
        entry.sources.insert(source.to_string());
        if let Some(agent) = agent.filter(|s| !s.trim().is_empty()) { entry.agents.insert(agent.to_string()); }
        if count { entry.session_count += 1; }
        entry.last_active_ms = entry.last_active_ms.max(updated_ms);
        if discovery.include_git && entry.branch.is_none() {
            entry.branch = branch.map(str::trim).filter(|b| !b.is_empty()).map(str::to_owned);
        }
    };
    if let Some(cwd) = context.cwd { record(cwd,"","current",None,0,None,false); }
    for s in &panel_sessions { record(&s.cwd,"","panel_session",Some(&s.agent),s.updated_ms,None,true); }
    for (dir,title) in &swarm_dirs { record(dir,title,"swarm",None,0,None,false); }
    for project in context.known_projects.iter().take(2000) { record(&project.path,&project.name,"panel_folder",None,0,None,false); }
    for h in &history { record(&h.cwd,"","history",Some(&h.agent),h.updated_at,h.branch.as_deref(),true); }

    let mut items: Vec<_> = map.into_values().collect();
    items.sort_by(|a,b| b.last_active_ms.cmp(&a.last_active_ms)
        .then_with(||b.session_count.cmp(&a.session_count)).then_with(||a.path.cmp(&b.path)));
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let total = items.len();
    let page_limit = discovery.limit();
    let initially_truncated = total > offset.saturating_add(page_limit);
    // Validate only bounded, matching results. Git probing is a separate,
    // explicit opt-in and never fans out past five candidates.
    let mut payload = Vec::new();
    let mut git_probes = 0;
    for mut item in items.into_iter().skip(offset).take(page_limit) {
        let Ok(dir) = validate_safe_path(&item.path,false,true) else { continue; };
        let clean = display_clean_path(&dir);
        let mut is_git = None;
        if discovery.include_git && git_probes < 5 {
            git_probes += 1;
            let present = dir.join(".git").exists();
            is_git = Some(present);
            if present {
                if let Ok(branch) = run_git_readonly(&dir,&["rev-parse","--abbrev-ref","HEAD"]).await {
                    if !branch.is_empty() { item.branch = Some(branch); }
                }
            }
        }
        payload.push(json!({
            "path":clean,"is_git":is_git,"git_branch":item.branch,
            "session_count":item.session_count,"agents":item.agents,
            "sources":item.sources,"last_active_ms":item.last_active_ms
        }));
    }
    let mut base = serde_json::Map::new();
    base.insert("scope".into(),json!(discovery.name()));
    base.insert("current_project".into(),json!(context.cwd));
    base.insert("offset".into(),json!(offset));
    base.insert("matched_metadata".into(),json!(total));
    base.insert("history".into(),json!(if discovery.scan_history() {"explicit_history_scan"} else if discovery.include_history {"matching_cached_metadata"} else {"not_requested"}));
    base.insert("git_branch_requested".into(),json!(discovery.include_git));
    let (out, returned, truncated) = serialize_bounded_json_list(base,"projects",Some("returned_projects"),&payload,initially_truncated,false,MAX_TOOL_OUTPUT_CHARS);
    Ok((out,format!("匹配项目 {returned} 个{}",if truncated {"（已截断）"} else {""})))
}

async fn exec_list_directory(args: &Value) -> Result<(String, String), String> {
    let raw_path = args
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let max_depth = args
        .get("max_depth")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .max(1) as usize;
    let offset = args["offset"].as_u64().unwrap_or(0);
    let include_hidden = args
        .get("include_hidden")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    tokio::task::spawn_blocking(move || {
        let root = validate_safe_path(&raw_path, false, true)?;
        let mut entries = Vec::new();
        let mut truncated = false;
        let mut skip = offset;

        fn walk(
            root: &Path,
            dir: &Path,
            depth: usize,
            max_depth: usize,
            include_hidden: bool,
            entries: &mut Vec<Value>,
            skip: &mut u64,
            truncated: &mut bool,
        ) {
            if depth > max_depth || *truncated {
                return;
            }
            let Ok(read_dir) = fs::read_dir(dir) else {
                return;
            };
            let mut items: Vec<fs::DirEntry> = read_dir.flatten().collect();
            items.sort_by_key(|e| e.file_name().to_string_lossy().to_ascii_lowercase());

            for entry in items {
                if entries.len() >= MAX_DIR_ENTRIES {
                    *truncated = true;
                    return;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let lower = name.to_ascii_lowercase();
                if !include_hidden && name.starts_with('.') && name != ".gitignore" {
                    continue;
                }
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                if ft.is_symlink() {
                    continue;
                }
                if ft.is_dir() {
                    if BLOCKED_PATH_SEGMENTS.contains(&lower.as_str()) {
                        continue;
                    }
                    let rel = entry
                        .path()
                        .strip_prefix(root)
                        .unwrap_or(&entry.path())
                        .to_string_lossy()
                        .replace('\\', "/");
                    let skipped = SKIP_DIRS.contains(&lower.as_str());
                    if *skip > 0 { *skip -= 1; } else { entries.push(json!({
                        "path": format!("{rel}/"),
                        "kind": "dir",
                        "skipped_subtree": skipped,
                    })); }
                    if !skipped && depth < max_depth {
                        walk(
                            root,
                            &entry.path(),
                            depth + 1,
                            max_depth,
                            include_hidden,
                            entries,
                            skip, truncated,
                        );
                    }
                } else if ft.is_file() {
                    if is_sensitive_filename(&name) {
                        continue;
                    }
                    if *skip > 0 { *skip -= 1; continue; }
                    let rel = entry
                        .path()
                        .strip_prefix(root)
                        .unwrap_or(&entry.path())
                        .to_string_lossy()
                        .replace('\\', "/");
                    let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    entries.push(json!({
                        "path": rel,
                        "kind": "file",
                        "size_bytes": size,
                    }));
                }
            }
        }

        walk(&root, &root, 1, max_depth, include_hidden, &mut entries, &mut skip, &mut truncated);
        let mut base = serde_json::Map::new();
        base.insert("offset".into(),json!(offset));
        base.insert("root".to_string(), json!(display_clean_path(&root)));
        let (out, count, final_truncated) = serialize_bounded_json_list(
            base,
            "entries",
            Some("count"),
            &entries,
            truncated,
            false,
            MAX_TOOL_OUTPUT_CHARS,
        );
        Ok((
            out,
            format!("{count} 项{}", if final_truncated { "（已截断）" } else { "" }),
        ))
    })
    .await
    .map_err(|err| format!("读取目录任务失败: {err}"))?
}

fn resolve_hashline_scope(
    args: &Value,
    context: &ToolContext<'_>,
    must_exist: bool,
) -> Result<(String, Value), String> {
    let raw_path = args
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "缺少 path 参数".to_string())?;
    let p = Path::new(raw_path);
    if !p.is_absolute() {
        let cwd = context.cwd.ok_or("相对路径需要当前绑定项目目录")?;
        let root = validate_safe_path(cwd, false, true)?;
        return Ok((root.to_string_lossy().into_owned(), args.clone()));
    }
    let validated = if must_exist {
        validate_safe_path(raw_path, true, false)?
    } else {
        validate_safe_write_path(raw_path)?
    };
    if let Some(cwd) = context.cwd {
        if let Ok(root) = validate_safe_path(cwd, false, true) {
            if let Ok(rel) = validated.strip_prefix(&root) {
                let mut next = args.clone();
                if let Some(obj) = next.as_object_mut() {
                    obj.insert("path".to_string(), json!(rel.to_string_lossy()));
                }
                return Ok((root.to_string_lossy().into_owned(), next));
            }
        }
    }
    // Global absolute path outside bound cwd: anchor hashline on the nearest
    // existing ancestor directory so nested `mode=create` paths work cleanly.
    let mut anchor = validated
        .parent()
        .ok_or_else(|| "目标路径缺少父目录".to_string())?
        .to_path_buf();
    while !anchor.exists() {
        anchor = anchor
            .parent()
            .ok_or_else(|| "目标路径缺少已存在的父目录".to_string())?
            .to_path_buf();
    }
    let canon_root = validate_safe_path(&anchor.to_string_lossy(), false, true)?;
    let rel = validated
        .strip_prefix(&anchor)
        .map_err(|_| "无法计算目标相对路径".to_string())?;
    let mut next = args.clone();
    if let Some(obj) = next.as_object_mut() {
        obj.insert("path".to_string(), json!(rel.to_string_lossy()));
    }
    Ok((canon_root.to_string_lossy().into_owned(), next))
}

async fn exec_read_file(args: &Value, context: &ToolContext<'_>) -> Result<(String, String), String> {
    let (cwd, scoped_args) = resolve_hashline_scope(args, context, true)?;
    let out = super::super::aureole_agent::hashline_read_shared(&cwd, scoped_args).await?;
    let raw_path = args.get("path").and_then(Value::as_str).unwrap_or("");
    Ok((out, format!("Hashline 读取 {}", compact_path_label(raw_path))))
}

async fn exec_search_files(args: &Value) -> Result<(String, String), String> {
    let raw_path = args
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if query.is_empty() {
        return Err("搜索关键词 query 不能为空".to_string());
    }
    let case_sensitive = args
        .get("case_sensitive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let file_ext = args
        .get("file_ext")
        .and_then(Value::as_str)
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let max_results = args
        .get("max_results")
        .and_then(Value::as_u64)
        .unwrap_or(40)
        .max(1).min(MAX_TOOL_OUTPUT_CHARS as u64) as usize;
    let offset = args["offset"].as_u64().unwrap_or(0);

    tokio::task::spawn_blocking(move || {
        let root = validate_safe_path(&raw_path, false, true)?;
        let needle = if case_sensitive {
            query.clone()
        } else {
            query.to_ascii_lowercase()
        };

        let mut matches = Vec::new();
        let mut files_scanned = 0usize;
        let mut truncated = false;

        let mut skip = offset;
        let mut dirs = vec![root.clone()];
        'search: while let Some(dir) = dirs.pop() {
            let Ok(read_dir) = fs::read_dir(dir) else { continue };
            let mut items: Vec<_> = read_dir.flatten().collect();
            items.sort_by_key(|e| e.file_name());
            let mut children = Vec::new();
            for entry in items {
                let Ok(ft) = entry.file_type() else { continue };
                let name = entry.file_name().to_string_lossy().into_owned();
                if ft.is_dir() {
                    let lower = name.to_ascii_lowercase();
                    if !name.starts_with('.') && !SKIP_DIRS.contains(&lower.as_str())
                        && !BLOCKED_PATH_SEGMENTS.contains(&lower.as_str()) {
                        children.push(entry.path());
                    }
                    continue;
                }
                if !ft.is_file() || is_sensitive_filename(&name) { continue; }
                let path = entry.path();
                if let Some(ext) = &file_ext {
                    if !path.extension().is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(ext)) { continue; }
                }
                use std::io::BufRead;
                let Ok(file) = fs::File::open(&path) else { continue };
                let mut reader = std::io::BufReader::new(file);
                if reader.fill_buf().map_or(true, |head| head.contains(&0)) { continue; }
                files_scanned += 1;
                let rel = path.strip_prefix(&root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                let mut bytes = Vec::new();
                for line_no in 1usize.. {
                    bytes.clear();
                    if !matches!(reader.read_until(b'\n', &mut bytes), Ok(n) if n > 0) { break; }
                    let line = String::from_utf8_lossy(&bytes);
                    let hit = if case_sensitive { line.contains(&needle) } else { line.to_ascii_lowercase().contains(&needle) };
                    if !hit { continue; }
                    if skip > 0 { skip -= 1; continue; }
                    if matches.len() == max_results {
                        truncated = true;
                        break 'search;
                    }
                    matches.push(format!("{rel}:{line_no}: {}", truncate_chars(line.trim(), 180)));
                }
            }
            dirs.extend(children.into_iter().rev());
        }

        let match_values: Vec<Value> = matches.into_iter().map(Value::String).collect();
        let mut base = serde_json::Map::new();
        base.insert("root".to_string(), json!(display_clean_path(&root)));
        base.insert("query".to_string(), json!(query));
        base.insert("offset".into(),json!(offset));
        base.insert("files_scanned".to_string(), json!(files_scanned));
        let (out, hit_count, final_truncated) = serialize_bounded_json_list(
            base,
            "matches",
            Some("match_count"),
            &match_values,
            truncated,
            false,
            MAX_TOOL_OUTPUT_CHARS,
        );
        Ok((
            out,
            format!(
                "{hit_count} 处命中（扫描 {files_scanned} 文件{}）",
                if final_truncated { "，已截断" } else { "" }
            ),
        ))
    })
    .await
    .map_err(|err| format!("搜索文件任务失败: {err}"))?
}

async fn exec_git_inspect(args: &Value) -> Result<(String, String), String> {
    let raw_path = args.get("path").and_then(Value::as_str).unwrap_or("");
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("status")
        .trim();
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(10)
        .max(1);
    let target_ref = args
        .get("target_ref")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;

    let repo_dir = validate_safe_path(raw_path, false, true)?;
    if let Some(r) = target_ref {
        if !is_safe_git_ref(r) {
            return Err(format!("非法的 git target_ref 参数: {r}"));
        }
    }

    let limit_str = limit.to_string();
    let stdout = match action {
        "status" => run_git_readonly(&repo_dir, &["status", "--short", "--branch"]).await?,
        "log" => {
            run_git_readonly(
                &repo_dir,
                &[
                    "log",
                    "-n",
                    &limit_str,
                    "--date=short",
                    "--pretty=format:%h %ad %an | %s",
                ],
            )
            .await?
        }
        "branches" => run_git_readonly(&repo_dir, &["branch", "-vv", "--no-color"]).await?,
        "diff_stat" => {
            if let Some(r) = target_ref {
                run_git_readonly(&repo_dir, &["diff", "--stat", r]).await?
            } else {
                run_git_readonly(&repo_dir, &["diff", "--stat"]).await?
            }
        }
        "diff" => {
            if let Some(r) = target_ref {
                run_git_readonly(&repo_dir, &["diff", "--no-color", r]).await?
            } else {
                run_git_readonly(&repo_dir, &["diff", "--no-color"]).await?
            }
        }
        other => return Err(format!("不支持的 git_inspect action: {other}")),
    };

    let line_count = stdout.lines().count();
    let total_chars = stdout.chars().count();
    let slice_start_byte = stdout
        .char_indices()
        .nth(offset)
        .map(|(idx, _)| idx)
        .unwrap_or(stdout.len());
    let remaining_stdout = &stdout[slice_start_byte..];
    let mut shell = serde_json::Map::new();
    shell.insert("repo".to_string(), json!(display_clean_path(&repo_dir)));
    shell.insert("action".to_string(), json!(action));
    shell.insert("lines".to_string(), json!(line_count));
    shell.insert("offset".to_string(), json!(offset));
    shell.insert("total_chars".to_string(), json!(total_chars));
    shell.insert("next_offset".to_string(), json!(total_chars));
    shell.insert("truncated".to_string(), json!(false));
    shell.insert("output".to_string(), json!(""));
    shrink_object_strings_to_budget(
        &mut shell,
        &["action", "output", "truncated"],
        MAX_TOOL_OUTPUT_CHARS.saturating_sub(96),
    );
    let base_chars = serde_json::to_string_pretty(&Value::Object(shell.clone()))
        .unwrap_or_default()
        .chars()
        .count();
    let max_encoded = MAX_TOOL_OUTPUT_CHARS.saturating_sub(base_chars);
    let max_raw = if action == "diff" {
        MAX_DIFF_CHARS
    } else {
        MAX_TOOL_OUTPUT_CHARS
    };
    let (body, truncated) = truncate_string_to_json_budget(remaining_stdout, max_raw, max_encoded);
    let consumed_chars = if truncated {
        body.trim_end_matches('…').chars().count()
    } else {
        remaining_stdout.chars().count()
    };
    let next_offset = (truncated && consumed_chars > 0)
        .then_some(offset.saturating_add(consumed_chars));
    if let Some(next) = next_offset {
        shell.insert("next_offset".to_string(), json!(next));
    } else {
        shell.remove("next_offset");
    }
    shell.insert("truncated".to_string(), json!(truncated));
    shell.insert(
        "output".to_string(),
        json!(if body.is_empty() { "(无输出)" } else { &body }),
    );
    let out = serde_json::to_string_pretty(&Value::Object(shell)).unwrap_or_default();
    Ok((
        out,
        format!("{action} · {line_count} 行{}", if truncated { "（已截断，可用 next_offset 续读）" } else { "" }),
    ))
}

async fn exec_list_sessions(state: &AppState, args: &Value, context: &ToolContext<'_>) -> Result<(String, String), String> {
    let agent_filter = args
        .get("agent")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let project_filter = args
        .get("project")
        .and_then(Value::as_str)
        .map(|s| s.trim().replace('\\', "/").to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(20)
        .max(1)
        .min(MAX_TOOL_OUTPUT_CHARS as u64) as usize;

    let current = context.cwd.map(normalize_path_key);
    let matches_project = |raw: &str| {
        if let Some(pf) = project_filter.as_deref() {
            raw.replace('\\', "/").to_ascii_lowercase().contains(pf)
        } else if let Some(cwd) = current.as_ref() {
            normalize_path_key(raw) == *cwd
        } else { true }
    };
    let panel_sessions = state.agent_sessions.read().await.clone();
    let include_history = args["include_history"].as_bool().unwrap_or(false);
    let history_fetch = offset.saturating_add(limit).saturating_add(1).max(200);
    let history = if include_history {
        transcripts::cached_history_sessions(|h| matches_project(&h.cwd) &&
            agent_filter.as_deref().is_none_or(|a| h.agent.eq_ignore_ascii_case(a)), history_fetch)
    } else { Vec::new() };

    let mut rows: Vec<Value> = Vec::new();
    let mut seen_ids = BTreeSet::new();
    let mut skip = offset;
    let mut has_more = false;

    for h in history {
        if !matches_project(&h.cwd) { continue; }
        seen_ids.insert(h.session_id.clone());
        if skip > 0 {
            skip -= 1;
            continue;
        }
        if rows.len() >= limit {
            has_more = true;
            break;
        }
        rows.push(json!({
            "session_id": h.session_id,
            "agent": h.agent,
            "title": truncate_chars(&h.title, 100),
            "cwd": h.cwd,
            "branch": h.branch,
            "model": h.model,
            "updated_at": h.updated_at,
            "last_message": h.last_message.map(|m| truncate_chars(&m, 160)),
            "path": h.path,
        }));
    }

    if !has_more {
        for s in panel_sessions {
            if let Some(af) = agent_filter.as_deref() {
                if !s.agent.eq_ignore_ascii_case(af) {
                    continue;
                }
            }
            if !matches_project(&s.cwd) { continue; }
            let sid = s.agent_session_id.clone().unwrap_or_else(|| s.id.clone());
            if seen_ids.contains(&sid) {
                continue;
            }
            seen_ids.insert(sid.clone());
            if skip > 0 {
                skip -= 1;
                continue;
            }
            if rows.len() >= limit {
                has_more = true;
                break;
            }
            rows.push(json!({
                "session_id": sid,
                "agent": s.agent,
                "title": truncate_chars(&s.title, 100),
                "cwd": s.cwd,
                "model": s.model,
                "updated_at": s.updated_ms,
                "panel_managed_id": s.id,
            }));
        }
    }

    let mut base = serde_json::Map::new();
    base.insert("offset".into(), json!(offset));
    base.insert("history".into(),json!(if include_history {"matching_cached_metadata"} else {"not_requested"}));
    let (out, count, truncated) = serialize_bounded_json_list(
        base,
        "sessions",
        Some("count"),
        &rows,
        has_more,
        false,
        MAX_TOOL_OUTPUT_CHARS,
    );
    Ok((
        out,
        format!("{count} 条会话{}", if truncated { "（已截断）" } else { "" }),
    ))
}

async fn exec_read_session(state: &AppState, args: &Value) -> Result<(String, String), String> {
    let raw_path = args
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let session_id = args
        .get("session_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let last_turns = args
        .get("last_turns")
        .and_then(Value::as_u64)
        .unwrap_or(8)
        .clamp(1, 20) as usize;

    if raw_path.is_none() && session_id.is_none() {
        return Err("请至少提供 path 或 session_id".to_string());
    }

    // A list_sessions row may be a panel session, not an external history index.
    // Use the same transcript reader as the conversation UI for either type.
    if raw_path.is_none() {
        if let Some(sid) = session_id.as_deref() {
            let panel = state.agent_sessions.read().await;
            let found = panel.iter().find(|s| s.id == sid)
                .or_else(|| panel.iter().find(|s| s.agent_session_id.as_deref() == Some(sid)))
                .cloned();
            drop(panel);
            if let Some(session) = found {
                let result = super::super::herdr::load_panel_chat_transcript(state, session, Some(last_turns), None).await?;
                if result["available"] != true {
                    return Err(result["reason"].as_str().unwrap_or("该面板会话暂无可读记录").to_string());
                }
                let detail: HerdrConversationDetail = serde_json::from_value(result["detail"].clone())
                    .map_err(|e| format!("读取面板会话记录失败: {e}"))?;
                return session_summary(detail, result["session_id"].as_str().or(Some(sid)), last_turns);
            }
        }
    }

    tokio::task::spawn_blocking(move || {
        let target_path = if let Some(p) = raw_path {
            PathBuf::from(p)
        } else {
            let sid = session_id.as_deref().unwrap_or("");
            let found = transcripts::cached_history_sessions(|h| h.session_id == sid || h.id == sid, 1)
                .into_iter().next()
                .ok_or_else(|| format!("未找到会话 {sid}（面板和已有历史索引均未命中）；请提供已知 transcript 路径。"))?;
            PathBuf::from(found.path)
        };

        if transcripts::session_agent_for_path(&target_path).is_none() {
            return Err("目标路径不是受支持的 Agent 会话记录文件".to_string());
        }

        let (transcript, _) = transcripts::load_session_path(&target_path, Some(400), None)
            .ok_or_else(|| "无法读取或解析该会话记录".to_string())?;

        session_summary(transcript.detail, transcript.session_id.as_deref().or(session_id.as_deref()), last_turns)
    })
    .await
    .map_err(|err| format!("读取会话记录任务失败: {err}"))?
}

fn session_summary(detail: HerdrConversationDetail, session_id: Option<&str>, last_turns: usize) -> Result<(String,String),String> {
    let loaded = detail.turns.len();
    let total = detail.total_turns.max(loaded);
    let start = loaded.saturating_sub(last_turns);
    let turns_json: Vec<Value> = detail.turns[start..]
        .iter()
        .map(|turn| {
            let mut text_parts = Vec::new();
            let mut tool_names = Vec::new();
            for block in &turn.blocks {
                if block.block_type == "text" {
                    if let Some(t) = block.text.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                        text_parts.push(truncate_chars(t, 1200));
                    }
                } else if let Some(tn) = block.tool_name.as_deref().filter(|s| !s.is_empty()) {
                    tool_names.push(tn.to_string());
                }
            }
            json!({
                "role": turn.role,
                "timestamp": turn.timestamp,
                "text": truncate_chars(&text_parts.join("\n"), 1600),
                "tools": tool_names,
            })
        })
        .collect();

    let initially_truncated = turns_json.len() < total;
    let mut base = serde_json::Map::new();
    base.insert("agent".to_string(), json!(detail.agent_type));
    base.insert("session_id".to_string(), json!(session_id));
    base.insert("title".to_string(), json!(detail.title));
    base.insert("model".to_string(), json!(detail.model));
    base.insert("total_turns".to_string(), json!(detail.total_turns));
    let (out, shown, final_truncated) = serialize_bounded_json_list(
        base,
        "turns",
        Some("shown_turns"),
        &turns_json,
        initially_truncated,
        true,
        MAX_TOOL_OUTPUT_CHARS,
    );
    Ok((
        out,
        format!(
            "最近 {shown}/{total} 轮{}",
            if final_truncated { "（已截断）" } else { "" }
        ),
    ))
}

async fn exec_inspect_hub_state(state: &AppState, args: &Value) -> Result<(String, String), String> {
    let section = args
        .get("section")
        .and_then(Value::as_str)
        .unwrap_or("summary")
        .trim();

    let nexus = state.stella_state.read().await.clone();
    if section == "summary" {
        return Ok((json!({"missions":nexus.missions.len(),"schedules":nexus.schedules.len(),
            "swarm_rooms":nexus.swarm_rooms.len(),"memories":nexus.memories.len()}).to_string(),"面板状态摘要".into()));
    }
    let mut obj = serde_json::Map::new();
    let mut initially_truncated = false;

    if matches!(section, "all" | "missions") {
        if nexus.missions.len() > 12 {
            initially_truncated = true;
        }
        let missions: Vec<Value> = nexus
            .missions
            .iter()
            .take(12)
            .map(|m| {
                let steps: Vec<Value> = m
                    .steps
                    .iter()
                    .map(|s| {
                        json!({
                            "title": s.title,
                            "kind": s.kind,
                            "target": s.target,
                            "cwd": s.cwd,
                            "status": s.status,
                            "result": s.result.as_deref().map(|r| truncate_chars(r, 400)),
                            "error": s.error.as_deref().map(|e| truncate_chars(e, 240)),
                        })
                    })
                    .collect();
                json!({
                    "id": m.id,
                    "goal": m.goal,
                    "status": m.status,
                    "created_at_ms": m.created_at_ms,
                    "steps": steps,
                })
            })
            .collect();
        obj.insert("missions".to_string(), json!(missions));
    }

    if matches!(section, "all" | "schedules") {
        let schedules: Vec<Value> = nexus
            .schedules
            .iter()
            .map(|s| {
                json!({
                    "name": s.name,
                    "target": s.target,
                    "interval_minutes": s.interval_minutes,
                    "enabled": s.enabled,
                    "last_run_ms": s.last_run_ms,
                    "last_status": s.last_status,
                })
            })
            .collect();
        obj.insert("schedules".to_string(), json!(schedules));
    }

    if matches!(section, "all" | "swarms") {
        if nexus.swarm_rooms.len() > 10 {
            initially_truncated = true;
        }
        let rooms: Vec<Value> = nexus
            .swarm_rooms
            .iter()
            .take(10)
            .map(|r| {
                let recent: Vec<Value> = r
                    .messages
                    .iter()
                    .rev()
                    .take(3)
                    .rev()
                    .map(|m| {
                        json!({
                            "sender": m.sender_name,
                            "content": truncate_chars(&m.content, 240),
                        })
                    })
                    .collect();
                json!({
                    "id": r.id,
                    "title": r.title,
                    "goal": r.goal,
                    "project_dir": r.project_dir,
                    "members": r.members.iter().map(|m| format!("{}({})", m.display_name, m.status)).collect::<Vec<_>>(),
                    "recent_messages": recent,
                })
            })
            .collect();
        obj.insert("swarm_rooms".to_string(), json!(rooms));
    }

    if matches!(section, "all" | "memories") {
        if nexus.memories.len() > 25 {
            initially_truncated = true;
        }
        let memories: Vec<Value> = nexus
            .memories
            .iter()
            .take(25)
            .map(|m| {
                json!({
                    "tag": m.tag,
                    "pinned": m.pinned,
                    "content": truncate_chars(&m.content, 240),
                })
            })
            .collect();
        obj.insert("memories".to_string(), json!(memories));
    }

    let (out, truncated) = serialize_bounded_json_sections(
        obj,
        &["memories", "missions", "swarm_rooms", "schedules"],
        initially_truncated,
        MAX_TOOL_OUTPUT_CHARS,
    );
    let detail = format!(
        "任务 {} · 定时 {} · 群聊/协作 {} · 记忆 {}{}",
        nexus.missions.len(),
        nexus.schedules.len(),
        nexus.swarm_rooms.len(),
        nexus.memories.len(),
        if truncated { "（已截断）" } else { "" }
    );
    Ok((out, detail))
}

fn validate_safe_write_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("路径不能为空".to_string());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("请提供本地绝对路径".to_string());
    }
    if is_drive_or_fs_root(&path) {
        return Err("出于安全限制，不允许直接操作磁盘根目录".to_string());
    }
    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                return Err("出于安全限制，写入路径不能包含 '..'".to_string());
            }
            Component::Normal(seg) => {
                let lower = seg.to_string_lossy().to_ascii_lowercase();
                if BLOCKED_PATH_SEGMENTS.contains(&lower.as_str()) {
                    return Err(format!("出于安全策略，禁止写入敏感或系统路径: {}", seg.to_string_lossy()));
                }
            }
            _ => {}
        }
    }
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "目标路径必须包含有效文件名".to_string())?;
    if is_sensitive_filename(fname) {
        return Err(format!("出于安全策略，禁止写入敏感文件: {fname}"));
    }
    if path.exists() {
        let canonical = fs::canonicalize(&path).map_err(|e| format!("无法访问目标路径: {e}"))?;
        if canonical.is_dir() {
            return Err("目标路径是目录，无法作为文件写入".to_string());
        }
        return Ok(canonical);
    }
    if let Some(parent) = path.parent() {
        if parent.exists() {
            let canonical_parent = fs::canonicalize(parent).map_err(|e| format!("无法访问父目录: {e}"))?;
            for comp in canonical_parent.components() {
                if let Component::Normal(seg) = comp {
                    let lower = seg.to_string_lossy().to_ascii_lowercase();
                    if BLOCKED_PATH_SEGMENTS.contains(&lower.as_str()) {
                        return Err(format!("出于安全策略，禁止写入敏感或系统路径: {}", seg.to_string_lossy()));
                    }
                }
            }
            return Ok(canonical_parent.join(fname));
        }
    }
    Ok(path)
}

async fn exec_write_file(
    state: &AppState,
    app: Option<&AppHandle>,
    args: &Value,
    context: &ToolContext<'_>,
) -> Result<(String, String), String> {
    let must_exist = matches!(args.get("mode").and_then(Value::as_str), Some("edit" | "append"));
    let (cwd, scoped_args) = resolve_hashline_scope(args, context, must_exist)?;
    let mut result = super::super::aureole_agent::hashline_write_shared(
        app, state, "Stella", "stella", &cwd, &scoped_args,
    )
    .await?;
    result["trail_cwd"] = json!(cwd);
    let path = result["path"].as_str().unwrap_or("");
    let mode = args.get("mode").and_then(Value::as_str).unwrap_or("write");
    Ok((result.to_string(), format!("Hashline {mode} {}", compact_path_label(path))))
}

fn exec_read_command_output(args: &Value) -> Result<(String, String), String> {
    let val = super::super::aureole_agent::read_command_output_shared("stella", args)?;
    let detail = format!("分页读取 {}", args["output_id"].as_str().unwrap_or(""));
    Ok((val.to_string(), detail))
}

async fn exec_run_command(args: &Value, context: &ToolContext<'_>) -> Result<(String, String), String> {
    let timeout_secs = args
        .get("timeout_secs")
        .and_then(Value::as_u64)
        .unwrap_or(60)
        .clamp(1, 180);
    let cwd_raw = args
        .get("cwd")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(context.cwd);
    let cwd_path = match cwd_raw {
        Some(raw) => validate_safe_path(raw, false, true)?,
        None => {
            let cwd = std::env::current_dir().map_err(|e| format!("无法获取当前工作目录: {e}"))?;
            validate_safe_path(&cwd.to_string_lossy(), false, true)?
        },
    };
    let cwd_str = cwd_path.to_string_lossy().into_owned();

    let (aureole_args, summary_cmd) = if let Some(program) = args
        .get("program")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let argv = args
            .get("args")
            .cloned()
            .unwrap_or_else(|| json!([]));
        (json!({ "program": program, "args": argv }), program.to_string())
    } else {
        let command = args
            .get("command")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "请提供 program+args 或 command 参数".to_string())?;
        #[cfg(target_os = "windows")]
        let payload = json!({
            "program": "powershell",
            "args": ["-NoProfile", "-NonInteractive", "-Command", command]
        });
        #[cfg(not(target_os = "windows"))]
        let payload = json!({
            "program": "sh",
            "args": ["-lc", command]
        });
        (payload, command.to_string())
    };

    let mut result = tokio::time::timeout(
        std::time::Duration::from_secs(timeout_secs),
        super::super::aureole_agent::run_command_shared("stella", &cwd_str, &aureole_args),
    )
    .await
    .map_err(|_| format!("命令执行超时（>{timeout_secs}s）"))??;

    if let Some(obj) = result.as_object_mut() {
        obj.insert("cwd".to_string(), json!(display_clean_path(&cwd_path)));
    }
    let ok = result["ok"].as_bool().unwrap_or(false);
    let code = result["exit_code"].as_i64().unwrap_or(-1);
    let detail = if ok {
        format!("exit 0 · {}", truncate_chars(&summary_cmd, 36))
    } else {
        format!("exit {code} · {}", truncate_chars(&summary_cmd, 36))
    };
    Ok((result.to_string(), detail))
}

async fn exec_send_to_session(
    state: &AppState,
    app: Option<&AppHandle>,
    args: &Value,
) -> Result<(String, String), String> {
    let app = app.ok_or_else(|| "当前上下文不支持向 Agent 会话发消息".to_string())?;
    let session_id = args
        .get("session_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "session_id 不能为空".to_string())?
        .to_string();
    let message = args
        .get("message")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "message 不能为空".to_string())?
        .to_string();
    let model = args
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let thinking = args
        .get("thinking")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let res = crate::commands::herdr::send_agent_session_internal(
        app,
        state,
        session_id.clone(),
        message,
        model,
        thinking,
        None,
        None,
        None,
    )
    .await?;

    let reply = res
        .get("reply")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let out = json!({
        "ok": true,
        "session_id": session_id,
        "reply": truncate_chars(&reply, 12_000),
        "model": res.get("actual_model").or_else(|| res.get("model")),
        "thinking": res.get("actual_thinking").or_else(|| res.get("thinking")),
    })
    .to_string();
    let detail = format!("已回复（{} 字）", reply.chars().count());
    Ok((out, detail))
}

async fn exec_create_agent_session(
    state: &AppState,
    app: Option<&AppHandle>,
    args: &Value,
    context: &ToolContext<'_>,
) -> Result<(String, String), String> {
    let app = app.ok_or_else(|| "当前上下文不支持创建 Agent 会话".to_string())?;
    let agent = args
        .get("agent")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "agent 不能为空".to_string())?
        .to_string();
    let message = args
        .get("message")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "message 不能为空".to_string())?
        .to_string();
    let cwd = args
        .get("cwd")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(context.cwd)
        .ok_or_else(|| "请提供项目目录 cwd（当前未绑定项目）".to_string())?
        .to_string();
    let title = args
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let model = args
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let thinking = args
        .get("thinking")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let session = crate::commands::herdr::create_agent_session_internal(
        app,
        state,
        agent.clone(),
        cwd,
        title,
        model.clone(),
        thinking.clone(),
    )
    .await?;

    let res = crate::commands::herdr::send_agent_session_internal(
        app,
        state,
        session.id.clone(),
        message,
        model,
        thinking,
        None,
        None,
        None,
    )
    .await?;

    let reply = res
        .get("reply")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let out = json!({
        "ok": true,
        "session_id": session.id,
        "agent": session.agent,
        "title": session.title,
        "cwd": session.cwd,
        "reply": truncate_chars(&reply, 12_000),
    })
    .to_string();
    let detail = format!("{} · {}（{} 字）", session.agent, truncate_chars(&session.id, 18), reply.chars().count());
    Ok((out, detail))
}

async fn exec_manage_memory(state: &AppState, args: &Value) -> Result<(String, String), String> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    match action {
        "add" => {
            let tag = args
                .get("tag")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("通用")
                .to_string();
            let content = args
                .get("content")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "add 操作需要提供 content".to_string())?
                .to_string();
            let pinned = args.get("pinned").and_then(Value::as_bool).unwrap_or(false);
            let memory = super::missions::new_memory(tag.clone(), content.clone(), pinned);
            let id = memory.id.clone();
            super::edit_state(state, |nexus| {
                nexus.memories.insert(0, memory.clone());
                Ok(())
            })
            .await?;
            crate::plugins::mirage::mirror_stella_add(state, &memory).await;
            let out = json!({ "ok": true, "action": "add", "id": id, "tag": tag, "pinned": pinned }).to_string();
            Ok((out, format!("已记录 [{tag}]")))
        }
        "delete" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "delete 操作需要提供 id".to_string())?
                .to_string();
            super::edit_state(state, |nexus| {
                nexus.memories.retain(|m| m.id != id);
                Ok(())
            })
            .await?;
            crate::plugins::mirage::mirror_stella_delete(state, &id).await;
            let out = json!({ "ok": true, "action": "delete", "id": id }).to_string();
            Ok((out, format!("已删除记忆 {id}")))
        }
        "clear" => {
            super::missions::clear_memories_internal(state).await?;
            let out = json!({ "ok": true, "action": "clear" }).to_string();
            Ok((out, "已清空全部长期记忆".to_string()))
        }
        _ => Err("manage_memory 的 action 只能是 add、delete 或 clear".to_string()),
    }
}

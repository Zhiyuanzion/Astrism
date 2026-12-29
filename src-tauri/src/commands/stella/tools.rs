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
use crate::models::AppState;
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
                "description": "查看工作区和面板中已知的本机项目。未传 scope 且无绑定项目时默认返回全部已知项目（all）；传 query 时按名称或路径搜索（search）。默认不遍历历史或执行 Git。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "scope": {"type":"string","enum":["all","search","current"],"description":"all 列出全部已知项目，search 按 query 搜索，current 仅查当前项目（未指定时自动回退为 all）"},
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
        json!({
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "只读分页查看本地文本文件内容，支持任意体积大文件流式按行号读取（返回 next_line 以便继续翻页）。自动拦截二进制文件与密钥/环境变量等敏感文件。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "要读取的本地文件绝对路径。" },
                        "start_line": { "type": "integer", "minimum": 1, "description": "起始行号（从 1 开始），默认 1；继续翻页时传上页 next_line。" },
                        "end_line": { "type": "integer", "minimum": 1, "description": "结束行号（含），默认从 start_line 起读 200 行，单页最多 300 行。" }
                    },
                    "required": ["path"]
                }
            }
        }),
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
                "name": "list_sessions",
                "description": "只读查看近期面板会话，按 Agent 或具体项目筛选；默认不扫描历史。需要历史时可选已有索引中的相关会话。",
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
                "description": "只读查看指定 Agent 会话的最近若干轮对话摘要（可通过 list_sessions 获取 path 或 session_id）。",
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
        json!({
            "type": "function",
            "function": {
                "name": "write_file",
                "description": "创建或写入本地文本文件（自动创建父目录，拦截敏感文件与系统/磁盘根目录）。用于新建文件、覆写或追加内容。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "目标文件的本地绝对路径。" },
                        "content": { "type": "string", "description": "要写入的 UTF-8 文本内容。" },
                        "append": { "type": "boolean", "description": "为 true 时追加到文件末尾，默认 false（覆写/新建）。" }
                    },
                    "required": ["path", "content"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "edit_file",
                "description": "精确替换本地文本文件中的指定片段（target -> replacement）。默认要求 target 唯一匹配，避免误改；多处替换可传 replace_all=true。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "要修改的本地文件绝对路径。" },
                        "target": { "type": "string", "description": "要替换的原文本片段（须精确匹配）。" },
                        "replacement": { "type": "string", "description": "替换后的新文本。" },
                        "replace_all": { "type": "boolean", "description": "是否替换所有匹配项，默认 false。" }
                    },
                    "required": ["path", "target", "replacement"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "run_command",
                "description": "在本机执行非交互式 shell 命令（如检测 CLI 是否安装、运行 npm/cargo/git/脚本、创建目录等），返回 exit_code、stdout 与 stderr。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "description": "要执行的命令行字符串。" },
                        "cwd": { "type": "string", "description": "可选，命令工作目录的绝对路径；省略时使用当前绑定项目目录。" },
                        "timeout_secs": { "type": "integer", "minimum": 1, "maximum": 180, "description": "可选，超时秒数，默认 60，最大 180。" }
                    },
                    "required": ["command"]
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
            let append = args.get("append").and_then(Value::as_bool).unwrap_or(false);
            (
                if append { "追加文件" } else { "写入文件" }.to_string(),
                compact_path_label(p),
            )
        }
        "edit_file" => {
            let p = str_arg("path");
            ("编辑文件".to_string(), compact_path_label(p))
        }
        "run_command" => {
            let cmd = str_arg("command");
            ("执行命令".to_string(), truncate_chars(cmd, 56))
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
        "read_file" => exec_read_file(&args).await,
        "search_files" => exec_search_files(&args).await,
        "git_inspect" => exec_git_inspect(&args).await,
        "read_project_lumen" => exec_read_project_lumen(state, &args, context).await,
        "list_sessions" => exec_list_sessions(state, &args, context).await,
        "query_agent_status" => status::query(state, &args).await,
        "read_session" => exec_read_session(&args).await,
        "inspect_hub_state" => exec_inspect_hub_state(state, &args).await,
        "write_file" => exec_write_file(&args).await,
        "edit_file" => exec_edit_file(&args).await,
        "run_command" => exec_run_command(&args, context).await,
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
    // Parse and reject an unscoped request before touching any project state.
    let discovery = Discovery::parse(args, context)?;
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

async fn exec_read_file(args: &Value) -> Result<(String, String), String> {
    let raw_path = args
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let start_line = args
        .get("start_line")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .max(1) as usize;
    let end_line_opt = args.get("end_line").and_then(Value::as_u64).map(|n| n as usize);

    tokio::task::spawn_blocking(move || {
        use std::io::BufRead;
        let file_path = validate_safe_path(&raw_path, true, false)?;
        let meta = fs::metadata(&file_path).map_err(|err| format!("无法读取文件信息: {err}"))?;
        let file_size = meta.len();

        let f = fs::File::open(&file_path).map_err(|err| format!("打开文件失败: {err}"))?;
        let mut reader = std::io::BufReader::new(f);
        let head = reader
            .fill_buf()
            .map_err(|err| format!("读取文件失败: {err}"))?;
        if head[..head.len().min(8192)].contains(&0) {
            return Err("目标文件看起来是二进制文件，不支持文本读取".to_string());
        }

        let default_end = start_line.saturating_add(199);
        let requested_end = end_line_opt.unwrap_or(default_end).max(start_line);
        let capped_end = requested_end.min(start_line.saturating_add(MAX_READ_LINES - 1));

        let clean_path = display_clean_path(&file_path);
        let mut shell = serde_json::Map::new();
        shell.insert("path".to_string(), json!(clean_path));
        shell.insert("file_size_bytes".to_string(), json!(file_size));
        shell.insert("total_lines".to_string(), json!(0usize));
        shell.insert("start_line".to_string(), json!(start_line));
        shell.insert("end_line".to_string(), json!(capped_end));
        shell.insert("next_line".to_string(), json!(capped_end.saturating_add(1)));
        shell.insert("truncated".to_string(), json!(false));
        shell.insert("content".to_string(), json!(""));
        shrink_object_strings_to_budget(
            &mut shell,
            &["content", "truncated"],
            MAX_TOOL_OUTPUT_CHARS.saturating_sub(96),
        );
        let base_chars = serde_json::to_string_pretty(&Value::Object(shell.clone()))
            .unwrap_or_default()
            .chars()
            .count();
        let max_body_encoded_chars = MAX_TOOL_OUTPUT_CHARS.saturating_sub(base_chars);

        let mut body = String::new();
        let mut body_encoded_chars = 0usize;
        let mut actual_end = start_line.saturating_sub(1);
        let mut char_truncated = false;
        let mut has_more_lines = false;
        let mut seen_lines = 0usize;
        let count_all_lines = file_size <= EXACT_LINE_COUNT_THRESHOLD;
        let mut raw_line = Vec::new();

        loop {
            raw_line.clear();
            let n = reader
                .read_until(b'\n', &mut raw_line)
                .map_err(|err| format!("读取文件失败: {err}"))?;
            if n == 0 {
                break;
            }
            seen_lines += 1;
            if seen_lines < start_line {
                continue;
            }
            if !char_truncated && seen_lines <= capped_end {
                let mut slice = raw_line.as_slice();
                if slice.ends_with(b"\n") {
                    slice = &slice[..slice.len() - 1];
                    if slice.ends_with(b"\r") {
                        slice = &slice[..slice.len() - 1];
                    }
                }
                let line_str = String::from_utf8_lossy(slice);
                let formatted = format!("{seen_lines:>5} | {line_str}\n");
                let encoded_len = json_escaped_chars_len(&formatted);
                if body_encoded_chars.saturating_add(encoded_len) > max_body_encoded_chars {
                    if body.is_empty() && max_body_encoded_chars > 32 {
                        let (clipped, _) = truncate_string_to_json_budget(
                            &formatted,
                            max_body_encoded_chars,
                            max_body_encoded_chars,
                        );
                        body.push_str(&clipped);
                        actual_end = seen_lines;
                    }
                    char_truncated = true;
                    has_more_lines = true;
                    if !count_all_lines {
                        break;
                    }
                } else {
                    body.push_str(&formatted);
                    body_encoded_chars = body_encoded_chars.saturating_add(encoded_len);
                    actual_end = seen_lines;
                }
            } else {
                has_more_lines = true;
                if !count_all_lines {
                    break;
                }
            }
        }

        let truncated = char_truncated || has_more_lines;
        let next_line = truncated.then_some(actual_end.saturating_add(1).max(start_line));
        if count_all_lines {
            shell.insert("total_lines".to_string(), json!(seen_lines));
        } else {
            shell.remove("total_lines");
        }
        shell.insert("end_line".to_string(), json!(actual_end));
        if let Some(next) = next_line {
            shell.insert("next_line".to_string(), json!(next));
        } else {
            shell.remove("next_line");
        }
        shell.insert("truncated".to_string(), json!(truncated));
        shell.insert("content".to_string(), json!(body));
        let out = serde_json::to_string_pretty(&Value::Object(shell)).unwrap_or_default();
        let total_label = if count_all_lines {
            format!("共 {seen_lines} 行")
        } else {
            format!("大文件 {} 字节", file_size)
        };
        Ok((
            out,
            format!(
                "L{start_line}-L{actual_end} / {total_label}{}",
                if truncated { "（已截断，可用 next_line 续读）" } else { "" }
            ),
        ))
    })
    .await
    .map_err(|err| format!("读取文件任务失败: {err}"))?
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

async fn exec_read_session(args: &Value) -> Result<(String, String), String> {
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

    tokio::task::spawn_blocking(move || {
        let target_path = if let Some(p) = raw_path {
            PathBuf::from(p)
        } else {
            let sid = session_id.as_deref().unwrap_or("");
            let found = transcripts::cached_history_sessions(|h| h.session_id == sid || h.id == sid, 1)
                .into_iter().next()
                .ok_or_else(|| format!("已有索引未找到会话 {sid}；请提供已知 transcript 路径或先从会话列表加载。"))?;
            PathBuf::from(found.path)
        };

        if transcripts::session_agent_for_path(&target_path).is_none() {
            return Err("目标路径不是受支持的 Agent 会话记录文件".to_string());
        }

        let (transcript, _) = transcripts::load_session_path(&target_path, Some(400), None)
            .ok_or_else(|| "无法读取或解析该会话记录".to_string())?;

        let total = transcript.detail.turns.len();
        let start = total.saturating_sub(last_turns);
        let turns_json: Vec<Value> = transcript.detail.turns[start..]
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

        let initially_truncated = turns_json.len() < transcript.detail.total_turns.max(total);
        let mut base = serde_json::Map::new();
        base.insert("agent".to_string(), json!(transcript.detail.agent_type));
        base.insert("session_id".to_string(), json!(transcript.session_id));
        base.insert("title".to_string(), json!(transcript.detail.title));
        base.insert("model".to_string(), json!(transcript.detail.model));
        base.insert("total_turns".to_string(), json!(transcript.detail.total_turns));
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
    })
    .await
    .map_err(|err| format!("读取会话记录任务失败: {err}"))?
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

async fn exec_write_file(args: &Value) -> Result<(String, String), String> {
    let raw_path = args.get("path").and_then(Value::as_str).unwrap_or("");
    let content = args
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| "缺少 content 参数".to_string())?;
    let append = args.get("append").and_then(Value::as_bool).unwrap_or(false);
    let path = validate_safe_write_path(raw_path)?;
    let content_owned = content.to_string();
    let path_for_io = path.clone();

    let (bytes, lines) = tokio::task::spawn_blocking(move || -> Result<(usize, usize), String> {
        if let Some(parent) = path_for_io.parent() {
            if !parent.exists() {
                fs::create_dir_all(parent).map_err(|e| format!("创建父目录失败: {e}"))?;
            }
        }
        if append {
            let mut file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path_for_io)
                .map_err(|e| format!("打开文件失败: {e}"))?;
            file.write_all(content_owned.as_bytes())
                .map_err(|e| format!("追加文件失败: {e}"))?;
        } else {
            fs::write(&path_for_io, content_owned.as_bytes())
                .map_err(|e| format!("写入文件失败: {e}"))?;
        }
        Ok((content_owned.len(), content_owned.lines().count()))
    })
    .await
    .map_err(|e| format!("写入任务失败: {e}"))??;

    let clean = display_clean_path(&path);
    let out = json!({
        "ok": true,
        "path": clean,
        "mode": if append { "append" } else { "write" },
        "bytes": bytes,
        "lines": lines,
    })
    .to_string();
    let detail = format!("{} {} ({bytes} B)", if append { "追加" } else { "写入" }, compact_path_label(&clean));
    Ok((out, detail))
}

async fn exec_edit_file(args: &Value) -> Result<(String, String), String> {
    let raw_path = args.get("path").and_then(Value::as_str).unwrap_or("");
    let target = args
        .get("target")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "target 不能为空".to_string())?;
    let replacement = args
        .get("replacement")
        .and_then(Value::as_str)
        .ok_or_else(|| "缺少 replacement 参数".to_string())?;
    let replace_all = args.get("replace_all").and_then(Value::as_bool).unwrap_or(false);
    let path = validate_safe_path(raw_path, true, false)?;
    let target_owned = target.to_string();
    let replacement_owned = replacement.to_string();
    let path_for_io = path.clone();

    let count = tokio::task::spawn_blocking(move || -> Result<usize, String> {
        let original = fs::read_to_string(&path_for_io)
            .map_err(|e| format!("读取文本文件失败: {e}"))?;
        let matches = original.matches(&target_owned).count();
        if matches == 0 {
            return Err("未在文件中找到精确匹配的 target 片段".to_string());
        }
        if matches > 1 && !replace_all {
            return Err(format!("target 在文件中出现了 {matches} 次；请提供更多上下文使其唯一，或设置 replace_all=true"));
        }
        let updated = if replace_all {
            original.replace(&target_owned, &replacement_owned)
        } else {
            original.replacen(&target_owned, &replacement_owned, 1)
        };
        fs::write(&path_for_io, updated.as_bytes())
            .map_err(|e| format!("保存修改失败: {e}"))?;
        Ok(if replace_all { matches } else { 1 })
    })
    .await
    .map_err(|e| format!("编辑任务失败: {e}"))??;

    let clean = display_clean_path(&path);
    let out = json!({
        "ok": true,
        "path": clean,
        "replacements": count,
    })
    .to_string();
    let detail = format!("替换 {count} 处 · {}", compact_path_label(&clean));
    Ok((out, detail))
}

async fn exec_run_command(args: &Value, context: &ToolContext<'_>) -> Result<(String, String), String> {
    let command = args
        .get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "command 不能为空".to_string())?;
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
        Some(raw) => Some(validate_safe_path(raw, false, true)?),
        None => None,
    };

    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-NonInteractive", "-Command", command]);
        #[allow(unused_imports)]
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
        c
    };
    #[cfg(not(target_os = "windows"))]
    let mut cmd = {
        let mut c = Command::new("sh");
        c.args(["-lc", command]);
        c
    };

    if let Some(ref dir) = cwd_path {
        cmd.current_dir(dir);
    }

    let output = tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), cmd.output())
        .await
        .map_err(|_| format!("命令执行超时（>{timeout_secs}s）"))?
        .map_err(|e| format!("启动命令失败: {e}"))?;

    let code = output.status.code().unwrap_or(-1);
    let stdout = truncate_chars(&String::from_utf8_lossy(&output.stdout), 12_000);
    let stderr = truncate_chars(&String::from_utf8_lossy(&output.stderr), 6_000);
    let out = json!({
        "ok": output.status.success(),
        "exit_code": code,
        "cwd": cwd_path.as_ref().map(|p| display_clean_path(p)),
        "stdout": stdout,
        "stderr": stderr,
    })
    .to_string();
    let detail = if output.status.success() {
        format!("exit 0 · {}", truncate_chars(command, 36))
    } else {
        format!("exit {code} · {}", truncate_chars(command, 36))
    };
    Ok((out, detail))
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(prefix: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("astrism-nexus-tools-{prefix}-{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sensitive_file_filter_blocks_secrets_and_allows_source_code() {
        for blocked in [
            ".env",
            ".env.local",
            ".env.production",
            "server.pem",
            "private.key",
            "id_rsa",
            "id_ed25519",
            "credentials.json",
            "secrets.yaml",
            "api_key.txt",
            ".npmrc",
            "client.p12",
        ] {
            assert!(is_sensitive_filename(blocked), "should block {blocked}");
        }
        for allowed in [
            "Cargo.toml",
            "package.json",
            "README.md",
            "stella.rs",
            "token_parser.rs",
            "auth_middleware.ts",
            "stella.js",
        ] {
            assert!(!is_sensitive_filename(allowed), "should allow {allowed}");
        }
    }

    #[tokio::test]
    async fn discovery_dispatcher_returns_only_matching_metadata_without_history_or_git() {
        use crate::models::{AppState, HubConfig, StellaState};
        use crate::commands::herdr::{AgentChatSession, HerdClient};
        use tokio::sync::RwLock;
        let dir=make_temp_dir("scoped-discovery");
        let target=dir.join("Astrism");
        let other=dir.join("Unrelated");
        fs::create_dir_all(target.join(".git")).unwrap();
        fs::create_dir_all(&other).unwrap();
        let target=target.to_string_lossy().into_owned();
        let other=other.to_string_lossy().into_owned();
        let state=AppState {
            http:reqwest::Client::new(),config:RwLock::new(HubConfig::default()),
            config_path:dir.join("config.json"),plugin_events:Default::default(),
            window_state_path:dir.join("window.json"),last_maximized:Default::default(),
            herdr:HerdClient::default(),agent_sessions_path:dir.join("sessions.json"),
            agent_sessions:RwLock::new(vec![AgentChatSession{cwd:other.clone(),agent:"codex".into(),..Default::default()}]),
            subagent_ext_path:dir.join("ext.ts"),stella_state_path:dir.join("nexus.json"),
            stella_state:RwLock::new(StellaState::default()),mirage_state_path:dir.join("mirage.json"),
            mirage_state:Default::default(),mcp:None,
        };
        let known=vec![KnownProject{path:target.clone(),name:"星群工程".into()}];
        let context=ToolContext{known_projects:&known,..Default::default()};
        let (raw,_)=execute_scoped(&state,None,"list_projects","{}",&context).await.unwrap();
        let result:Value=serde_json::from_str(&raw).unwrap();
        assert_eq!(result["returned_projects"],2);
        let (raw,_)=execute_scoped(&state,None,"list_projects",r#"{"scope":"search","query":"星群工程"}"#,&context).await.unwrap();
        let result:Value=serde_json::from_str(&raw).unwrap();
        assert_eq!(result["returned_projects"],1);
        assert_eq!(result["history"],"not_requested");
        assert_eq!(result["git_branch_requested"],false);
        assert!(result["projects"][0]["is_git"].is_null());
        assert!(result["projects"][0]["path"].as_str().unwrap().contains("Astrism"));
        assert!(!raw.contains("Unrelated"));
        let (raw,_)=execute_scoped(&state,None,"list_projects",r#"{"scope":"all"}"#,&context).await.unwrap();
        let result:Value=serde_json::from_str(&raw).unwrap();
        assert_eq!(result["returned_projects"],2);
        assert_eq!(result["history"],"not_requested");
        assert!(result["projects"].as_array().unwrap().iter().all(|p| p["is_git"].is_null()));
        let current=ToolContext{cwd:Some(&target),known_projects:&known,..Default::default()};
        let (raw,_)=execute_scoped(&state,None,"list_projects","{}",&current).await.unwrap();
        assert!(!raw.contains("Unrelated"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_drive_root_and_unsafe_git_refs() {
        #[cfg(target_os = "windows")]
        {
            assert!(validate_safe_path(r"C:\", false, true).is_err());
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert!(validate_safe_path("/", false, true).is_err());
        }
        assert!(is_safe_git_ref("HEAD~1"));
        assert!(is_safe_git_ref("origin/main"));
        assert!(!is_safe_git_ref("--exec=evil"));
        assert!(!is_safe_git_ref("-n"));
        assert!(!is_safe_git_ref("main..HEAD"));
    }

    #[tokio::test]
    async fn list_read_and_search_respect_security_and_line_ranges() {
        let dir = make_temp_dir("fs");
        fs::write(dir.join(".env"), "API_KEY=super-secret").unwrap();
        fs::write(dir.join("notes.md"), "line1\nhello world\nline3\nline4\n").unwrap();
        fs::create_dir_all(dir.join("node_modules")).unwrap();
        fs::write(dir.join("node_modules").join("dep.js"), "hello world").unwrap();

        let (dir_json, _) = exec_list_directory(&json!({
            "path": dir.to_string_lossy(),
            "max_depth": 2
        }))
        .await
        .unwrap();
        assert!(dir_json.contains("notes.md"));
        assert!(!dir_json.contains(".env"));
        assert!(!dir_json.contains("dep.js"));

        assert!(exec_read_file(&json!({
            "path": dir.join(".env").to_string_lossy()
        }))
        .await
        .is_err());

        let (read_json, _) = exec_read_file(&json!({
            "path": dir.join("notes.md").to_string_lossy(),
            "start_line": 2,
            "end_line": 3
        }))
        .await
        .unwrap();
        assert!(read_json.contains("hello world"));
        assert!(read_json.contains("line3"));
        assert!(!read_json.contains("line4"));

        let (search_json, _) = exec_search_files(&json!({
            "path": dir.to_string_lossy(),
            "query": "HELLO"
        }))
        .await
        .unwrap();
        assert!(search_json.contains("notes.md:2"));
        assert!(!search_json.contains("dep.js"));
        assert!(!search_json.contains(".env"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn list_directory_normal_small_dir_is_not_truncated() {
        let dir = make_temp_dir("small");
        fs::write(dir.join("a.txt"), "alpha").unwrap();
        fs::write(dir.join("b.txt"), "beta").unwrap();

        let (out, summary) = exec_list_directory(&json!({
            "path": dir.to_string_lossy(),
            "max_depth": 1
        }))
        .await
        .unwrap();

        assert!(out.chars().count() <= MAX_TOOL_OUTPUT_CHARS);
        let parsed: Value = serde_json::from_str(&out).expect("must be valid JSON");
        assert_eq!(parsed["truncated"], false);
        assert_eq!(parsed["count"], 2);
        let entries = parsed["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        assert!(!summary.contains("已截断"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn pages_reach_deep_large_files_and_late_entries() {
        let dir = make_temp_dir("paging");
        let deep = dir.join("a/b/c/d/e/f/g/h/i/j");
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("deep.txt"),format!("{}\nneedle last\n","x".repeat(600*1024))).unwrap();
        for i in 0..201 { fs::write(dir.join(format!("item{i:03}")), "needle").unwrap(); }
        let mut offset = 0;
        loop {
            let (out,_) = exec_list_directory(&json!({"path":dir,"offset":offset})).await.unwrap();
            let page: Value = serde_json::from_str(&out).unwrap();
            offset += page["count"].as_u64().unwrap();
            if page["truncated"] == false { break; }
            assert_eq!(page["next_offset"],offset);
        }
        assert_eq!(offset,202);
        let (out,_) = exec_search_files(&json!({"path":dir,"query":"needle","offset":201})).await.unwrap();
        assert!(out.contains("deep.txt:2: needle last"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn list_directory_under_entry_cap_truncates_as_valid_json_when_over_char_budget() {
        let dir = make_temp_dir("long");
        // Use a few long-named subdirectories (depth 2) so each relative path is ~140-160 chars
        // while staying safely below Windows MAX_PATH (260).
        let base_len = dir.to_string_lossy().chars().count();
        let max_total = 240usize;
        let avail = max_total.saturating_sub(base_len + 2);
        let sub_len = (avail / 2).clamp(20, 75);
        let file_stem_len = (avail.saturating_sub(sub_len + 8)).clamp(20, 75);

        let total_files = 140usize;
        assert!(total_files < MAX_DIR_ENTRIES);
        let per_sub = 35usize;
        for group in 0..(total_files / per_sub) {
            let sub_name = format!("d{group:02}_{}", "s".repeat(sub_len.saturating_sub(4)));
            let sub_dir = dir.join(&sub_name);
            fs::create_dir_all(&sub_dir).unwrap();
            for i in 0..per_sub {
                let fname = format!("f{i:02}_{}.txt", "n".repeat(file_stem_len.saturating_sub(4)));
                fs::write(sub_dir.join(fname), "x").unwrap();
            }
        }

        let (out, summary) = exec_list_directory(&json!({
            "path": dir.to_string_lossy(),
            "max_depth": 2
        }))
        .await
        .unwrap();

        assert!(
            out.chars().count() <= MAX_TOOL_OUTPUT_CHARS,
            "output length {} exceeded {}",
            out.chars().count(),
            MAX_TOOL_OUTPUT_CHARS
        );
        let parsed: Value = serde_json::from_str(&out).expect("output must be valid JSON");
        assert_eq!(parsed["truncated"], true, "must mark truncated=true when budget-trimmed");
        let entries = parsed["entries"].as_array().expect("entries must be array");
        assert_eq!(parsed["count"].as_u64().unwrap() as usize, entries.len());
        assert!(!entries.is_empty());
        assert!(entries.len() < total_files + (total_files / per_sub));
        assert!(summary.contains("已截断"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bounded_json_list_handles_projects_budget_upstream_cap_and_keep_from_end() {
        // Simulate exec_list_projects with < 50 items whose serialized JSON exceeds budget.
        let projects: Vec<Value> = (0..40)
            .map(|i| {
                json!({
                    "path": format!("/very/long/project/path/{i}/{}", "segment/".repeat(70)),
                    "is_git": true,
                    "git_branch": "main",
                    "session_count": i,
                    "agents": ["claude", "codex"],
                    "sources": ["history"],
                    "last_active_ms": 1_700_000_000_000u64 + i as u64,
                })
            })
            .collect();
        let mut base = serde_json::Map::new();
        base.insert("total_projects".to_string(), json!(projects.len()));
        let (out, returned, truncated) = serialize_bounded_json_list(
            base,
            "projects",
            Some("returned_projects"),
            &projects,
            false,
            false,
            MAX_TOOL_OUTPUT_CHARS,
        );
        assert!(out.chars().count() <= MAX_TOOL_OUTPUT_CHARS);
        let parsed: Value = serde_json::from_str(&out).expect("must be valid JSON");
        assert!(truncated);
        assert_eq!(parsed["truncated"], true);
        assert_eq!(parsed["total_projects"], 40);
        assert_eq!(parsed["returned_projects"], returned);
        assert_eq!(parsed["projects"].as_array().unwrap().len(), returned);
        assert!(returned > 0 && returned < 40);

        // Upstream cap (initially_truncated = true) must stay true even when within budget.
        let small = vec![json!("a"), json!("b")];
        let (out_cap, cap_count, cap_trunc) = serialize_bounded_json_list(
            serde_json::Map::new(),
            "items",
            Some("count"),
            &small,
            true,
            false,
            1000,
        );
        let parsed_cap: Value = serde_json::from_str(&out_cap).unwrap();
        assert!(cap_trunc);
        assert_eq!(cap_count, 2);
        assert_eq!(parsed_cap["truncated"], true);

        // keep_from_end retains trailing entries when trimming.
        let turns: Vec<Value> = (0..10)
            .map(|i| json!({ "idx": i, "text": "x".repeat(80) }))
            .collect();
        let (out_tail, tail_count, tail_trunc) = serialize_bounded_json_list(
            serde_json::Map::new(),
            "turns",
            Some("shown_turns"),
            &turns,
            false,
            true,
            450,
        );
        assert!(out_tail.chars().count() <= 450);
        let parsed_tail: Value = serde_json::from_str(&out_tail).unwrap();
        assert!(tail_trunc);
        assert_eq!(parsed_tail["truncated"], true);
        let tail_arr = parsed_tail["turns"].as_array().unwrap();
        assert_eq!(tail_arr.len(), tail_count);
        assert!(tail_count > 0 && tail_count < 10);
        assert_eq!(tail_arr.last().unwrap()["idx"], 9);

        // Oversized metadata string with empty list still produces valid bounded JSON.
        let mut huge_base = serde_json::Map::new();
        huge_base.insert("root".to_string(), json!("p".repeat(500)));
        let (out_meta, meta_count, meta_trunc) = serialize_bounded_json_list(
            huge_base,
            "entries",
            Some("count"),
            &[],
            false,
            false,
            160,
        );
        assert!(out_meta.chars().count() <= 160);
        let parsed_meta: Value = serde_json::from_str(&out_meta).unwrap();
        assert!(meta_trunc);
        assert_eq!(meta_count, 0);
        assert_eq!(parsed_meta["truncated"], true);
        assert_eq!(parsed_meta["entries"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn bounded_json_sections_and_json_string_budget_stay_valid() {
        let mut obj = serde_json::Map::new();
        obj.insert(
            "memories".to_string(),
            json!((0..20).map(|i| json!({ "content": format!("m{i}-{}", "z".repeat(120)) })).collect::<Vec<_>>()),
        );
        obj.insert(
            "schedules".to_string(),
            json!((0..5).map(|i| json!({ "name": format!("s{i}") })).collect::<Vec<_>>()),
        );
        let (out, truncated) =
            serialize_bounded_json_sections(obj, &["memories", "schedules"], false, 900);
        assert!(out.chars().count() <= 900);
        let parsed: Value = serde_json::from_str(&out).unwrap();
        assert!(truncated);
        assert_eq!(parsed["truncated"], true);
        assert!(parsed["memories"].as_array().unwrap().len() < 20);

        // Escaped quotes double in JSON length.
        let quotes = "\"".repeat(50);
        let (trimmed, was_trimmed) = truncate_string_to_json_budget(&quotes, 100, 30);
        assert!(was_trimmed);
        assert!(json_escaped_chars_len(&trimmed) <= 30);
        assert!(trimmed.ends_with('…'));
    }

    #[tokio::test]
    async fn read_file_with_heavy_json_escaping_stays_within_budget() {
        let dir = make_temp_dir("escape");
        let file = dir.join("quotes.txt");
        let line = format!("{}\n", "\"".repeat(200));
        fs::write(&file, line.repeat(80)).unwrap();

        let (out, _) = exec_read_file(&json!({
            "path": file.to_string_lossy(),
            "start_line": 1,
            "end_line": 80
        }))
        .await
        .unwrap();

        assert!(
            out.chars().count() <= MAX_TOOL_OUTPUT_CHARS,
            "read_file output {} exceeded {}",
            out.chars().count(),
            MAX_TOOL_OUTPUT_CHARS
        );
        let parsed: Value = serde_json::from_str(&out).expect("must be valid JSON");
        assert_eq!(parsed["truncated"], true);
        assert!(parsed["next_line"].as_u64().is_some());

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn read_file_streams_files_larger_than_2mb_with_next_line() {
        let dir = std::env::temp_dir().join(format!(
            "astrism-large-stream-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("big.log");
        // Write > 2.5 MiB to verify the old 2 MiB hard cap is gone.
        let line = format!("{}\n", "a".repeat(1000));
        let mut content = String::with_capacity(2_600_000);
        for _ in 0..2600 {
            content.push_str(&line);
        }
        fs::write(&file, &content).unwrap();

        let (out1, _) = exec_read_file(&json!({
            "path": file.to_string_lossy(),
            "start_line": 1,
            "end_line": 10
        }))
        .await
        .unwrap();
        let p1: Value = serde_json::from_str(&out1).unwrap();
        assert_eq!(p1["truncated"], true);
        let next = p1["next_line"].as_u64().unwrap();
        assert_eq!(next, 11);

        let (out2, _) = exec_read_file(&json!({
            "path": file.to_string_lossy(),
            "start_line": next,
            "end_line": next + 4
        }))
        .await
        .unwrap();
        let p2: Value = serde_json::from_str(&out2).unwrap();
        assert_eq!(p2["start_line"], 11);
        assert_eq!(p2["end_line"], 15);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn definitions_expose_all_stella_work_tools() {
        let defs = definitions();
        let names: Vec<&str> = defs
            .iter()
            .filter_map(|d| d["function"]["name"].as_str())
            .collect();
        assert_eq!(
            names,
            vec![
                "query_astrism_guide",
                "recall_memory",
                "list_projects",
                "list_directory",
                "read_file",
                "search_files",
                "git_inspect",
                "read_project_lumen",
                "list_sessions",
                "query_agent_status",
                "read_session",
                "inspect_hub_state",
                "write_file",
                "edit_file",
                "run_command",
                "send_to_session",
                "create_agent_session",
                "manage_memory",
            ]
        );
    }

    #[tokio::test]
    async fn write_and_edit_file_tools_work_and_block_secrets() {
        let dir = make_temp_dir("write-edit");
        let file = dir.join("nested").join("note.txt");

        let (out, _) = exec_write_file(&json!({
            "path": file.to_string_lossy(),
            "content": "hello\nworld\nhello\n"
        }))
        .await
        .unwrap();
        let parsed: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed["ok"], true);
        assert_eq!(fs::read_to_string(&file).unwrap(), "hello\nworld\nhello\n");

        // Duplicate target without replace_all should fail safely.
        assert!(exec_edit_file(&json!({
            "path": file.to_string_lossy(),
            "target": "hello",
            "replacement": "hi"
        }))
        .await
        .is_err());

        // Unique target succeeds.
        exec_edit_file(&json!({
            "path": file.to_string_lossy(),
            "target": "world",
            "replacement": "stella"
        }))
        .await
        .unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "hello\nstella\nhello\n");

        // replace_all succeeds.
        exec_edit_file(&json!({
            "path": file.to_string_lossy(),
            "target": "hello",
            "replacement": "hi",
            "replace_all": true
        }))
        .await
        .unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "hi\nstella\nhi\n");

        // Sensitive filename is blocked.
        let secret = dir.join(".env");
        assert!(exec_write_file(&json!({
            "path": secret.to_string_lossy(),
            "content": "SECRET=1"
        }))
        .await
        .is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}

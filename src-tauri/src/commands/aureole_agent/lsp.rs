//! Native stdio LSP client, using configured or installed language servers.
mod discovery;
use discovery::installed_server;
use super::{base_tools, command_cwd, resolve_command_program};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, process::Stdio, time::Duration};
use tokio::{io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader}, process::Command, time::timeout};
use url::Url;

const MAX_FRAME: usize = 4 * 1024 * 1024;
const MAX_HEADER: usize = 8192;
const MAX_ITEMS: usize = 80;
const IO_IDLE: Duration = crate::commands::herdr::COLLABORATION_IDLE_LIMIT;

#[derive(Debug, Clone, Deserialize, Serialize)]
struct Server {
    language: String,
    extensions: Vec<String>,
    #[serde(default)]
    workspace: String,
    program: String,
    #[serde(default)]
    args: Vec<String>,
}

fn servers(raw: &str) -> Result<Vec<Server>, String> {
    if raw.trim().is_empty() { return Ok(vec![]); }
    let mut entries: Vec<Server> = serde_json::from_str(raw).map_err(|_| "LSP 配置必须是语言服务器 JSON 数组".to_string())?;
    for s in &mut entries {
        s.language = s.language.trim().to_owned();
        s.program = s.program.trim().to_owned();
        s.workspace = s.workspace.trim().to_owned();
        s.extensions = s.extensions.iter().map(|e| e.trim().trim_start_matches('.').to_owned()).filter(|e| !e.is_empty()).collect();
        if s.language.is_empty() || s.program.is_empty() || s.extensions.is_empty() {
            return Err("LSP 配置需包含 language、extensions 和 program".into());
        }
    }
    Ok(entries)
}
pub(crate) fn normalize_config(raw: &str) -> Result<String, String> {
    let entries = servers(raw)?;
    if entries.is_empty() { Ok(String::new()) }
    else { serde_json::to_string(&entries).map_err(|_| "无法编码 LSP 配置".into()) }
}

pub(super) fn definition() -> Value {
    json!({"type":"function","function":{
        "name":"lsp_query", "description":"使用已安装或用户配置的 LSP 查询代码语义。definition 跳定义、references 查引用、hover 查看类型/文档、document_symbols 枚举文件符号。path 可为相对路径或绝对路径；结果包含工作树外的依赖定义。line/character 从 0 开始，character 是 UTF-16 码元，不是 UTF-8 字节；document_symbols 不需要位置。不修改文件。",
        "parameters":{"type":"object","additionalProperties":false,
        "required":["operation","path"],"properties":{
            "operation":{"type":"string","enum":["definition","references","hover","document_symbols"]},
            "path":{"type":"string"},"line":{"type":"integer","minimum":0},
            "character":{"type":"integer","minimum":0}
        }}
    }})
}

fn document(cwd: &str, raw: &str) -> Result<PathBuf, String> {
    let p = Path::new(raw);
    let path = if p.is_absolute() { p.to_path_buf() } else { Path::new(cwd).join(p) };
    base_tools::validate_safe_path(&path.to_string_lossy(), true, false)
}

fn file_uri(path: &Path) -> Result<String, String> {
    // canonicalize on Windows emits the verbatim UNC/drive form. url handles
    // ordinary drive paths and UNC, not the Win32 verbatim prefix.
    #[cfg(windows)]
    let adjusted = {
        let p = path.to_string_lossy();
        if let Some(unc) = p.strip_prefix(r"\\?\UNC\") {
            PathBuf::from(format!(r"\\{unc}"))
        } else if let Some(normal) = p.strip_prefix(r"\\?\") {
            PathBuf::from(normal)
        } else { path.to_path_buf() }
    };
    #[cfg(windows)]
    let path = adjusted.as_path();
    Url::from_file_path(path).map(|u| u.to_string()).map_err(|_| "无法构造 LSP 文件 URI".into())
}
fn position(text: &str, args: &Value) -> Result<Value, String> {
    let line = args["line"].as_u64().filter(|n| *n <= u32::MAX as u64).ok_or("line 必须是非负整数")? as usize;
    let ch = args["character"].as_u64().filter(|n| *n <= u32::MAX as u64).ok_or("character 必须是非负 UTF-16 位置")? as usize;
    // LSP recognizes LF, CRLF and lone CR as line terminators.
    let normalized = text.replace("\r\n","\n").replace('\r',"\n");
    let s = normalized.split('\n').nth(line).ok_or("line 超出文件范围")?;
    let mut units = 0;
    for c in s.chars() {
        if units == ch { break; }
        units += c.len_utf16();
    }
    if units != ch { return Err("character 超出本行或位于 UTF-16 代理对中间".into()); }
    Ok(json!({"line":line,"character":ch}))
}
pub(super) fn available(_raw: &str, cwd: &str) -> bool {
    // Missing configuration or an uninstalled server should be an actionable
    // tool result, not an invisible tool. Discovery is lazy, just on query.
    Path::new(cwd).is_dir()
}

fn executable(path: &Path) -> bool {
    let Ok(meta)=path.metadata() else {return false};
    if !meta.is_file() {return false;}
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))] {true}
}

pub(crate) fn in_path(program: &str) -> Option<PathBuf> {
    let resolved = resolve_command_program(program);
    if resolved.is_absolute() && executable(&resolved) { return Some(resolved); }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|dir| dir.join(program))
        .find(|p| executable(p)).and_then(|p| std::path::absolute(p).ok())
}

fn program_for(server: &Server, cwd: &Path) -> PathBuf {
    let program=&server.program;
    let p = Path::new(program);
    if p.is_absolute() { p.to_path_buf() }
    else if p.components().count() > 1 { cwd.join(&server.workspace).join(p) }
    else { in_path(program).unwrap_or_else(|| p.to_path_buf()) }
}

fn configured_for<'a>(entries:&'a [Server],root:&Path,ext:&str)->Option<&'a Server>{
    let mut chosen: Option<(usize, &Server)> = None;
    for s in entries {
        if !s.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)) { continue; }
        let rank = if s.workspace.is_empty() { 0 } else {
            let Ok(scope) = std::fs::canonicalize(root.join(&s.workspace)) else { continue; };
            if !root.starts_with(&scope) { continue; }
            scope.components().count()
        };
        // The most specific configured workspace wins. In a tie, preserve the
        // user's list order. A blank workspace is a reusable global default.
        if chosen.as_ref().is_none_or(|(best, _)| rank > *best) { chosen = Some((rank, s)); }
    }
    chosen.map(|(_,s)|s)
}

fn configured_server(raw: &str, cwd: &str, file: &Path) -> Result<Server, String> {
    let ext = file.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
    let root = std::fs::canonicalize(cwd).map_err(|_| "当前项目目录不存在")?;
    let mut server = configured_for(&servers(raw)?,&root,&ext).cloned().or_else(|| installed_server(&ext))
        .ok_or_else(|| format!("没有找到 .{ext} 的 LSP 服务器。请安装对应语言服务器并加入 PATH，或在 Aureole 的 LSP 设置中配置。"))?;
    let path=program_for(&server,&root);
    if !path.is_absolute() || !executable(&path) {
        return Err(format!("未找到可执行的 LSP 服务器 {}，请检查程序路径或 PATH。",path.display()));
    }
    server.program=path.to_string_lossy().into_owned();
    Ok(server)
}

async fn read_packet(reader: &mut (impl AsyncRead + Unpin)) -> Result<Value,String> {
    let mut header = Vec::new();
    loop {
        let b = reader.read_u8().await.map_err(|_| "LSP 连接已断开或首部不完整")?;
        header.push(b);
        if header.len() > MAX_HEADER { return Err("LSP 消息首部过大".into()); }
        if header.ends_with(b"\r\n\r\n") { break; }
    }
    let header = std::str::from_utf8(&header).map_err(|_| "LSP 首部不是 UTF-8")?;
    let mut length = None;
    for line in header.trim_end_matches("\r\n").split("\r\n") {
        let (k,v) = line.split_once(':').ok_or("LSP 首部格式无效")?;
        if k.eq_ignore_ascii_case("Content-Length") {
            let n = v.trim().parse::<usize>().map_err(|_| "无效的 LSP Content-Length")?;
            if length.replace(n).is_some() || n == 0 || n > MAX_FRAME { return Err("LSP Content-Length 重复或超限".into()); }
        }
    }
    let mut body = vec![0; length.ok_or("LSP 缺少 Content-Length")?];
    reader.read_exact(&mut body).await.map_err(|_| "LSP 消息体不完整")?;
    serde_json::from_slice(&body).map_err(|_| "LSP JSON 解析失败".into())
}
async fn send_packet(writer: &mut (impl AsyncWrite + Unpin), packet: Value) -> Result<(),String> {
    let raw = serde_json::to_vec(&packet).map_err(|_| "LSP JSON 编码失败")?;
    if raw.len() > MAX_FRAME { return Err("LSP 请求过大".into()); }
    timeout(IO_IDLE, async {
    writer.write_all(format!("Content-Length: {}\r\n\r\n",raw.len()).as_bytes()).await
        .map_err(|_| "LSP 写入失败")?;
    writer.write_all(&raw).await.map_err(|_| "LSP 写入失败")?;
    writer.flush().await.map_err(|_| "LSP 刷新失败".to_string())
    }).await.map_err(|_| "LSP 写入空闲超时")?
}

struct Client<R,W> { reader: R, writer: W, next_id: u64, root_uri: String }
impl<R: AsyncRead+Unpin, W: AsyncWrite+Unpin> Client<R,W> {
    async fn notify(&mut self, method: &str, params: Value) -> Result<(),String> {
        send_packet(&mut self.writer,json!({"jsonrpc":"2.0","method":method,"params":params})).await
    }
    async fn request(&mut self, method: &str, params: Value) -> Result<Value,String> {
        self.next_id += 1;
        let id = self.next_id;
        send_packet(&mut self.writer,json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})).await?;
        // Indexing may take arbitrarily many progress notifications.
        loop {
            let p = timeout(IO_IDLE, read_packet(&mut self.reader)).await
                .map_err(|_| "LSP 等待服务器响应空闲超时")??;
            if p["jsonrpc"] != "2.0" { return Err("无效的 LSP JSON-RPC 版本".into()); }
            if let Some(method) = p["method"].as_str() {
                if let Some(server_id) = p.get("id").filter(|v| v.is_string() || v.is_i64()) {
                    // Never execute workspace/applyEdit, workspace/executeCommand,
                    // window/showDocument, configuration-derived commands, etc.
                    let result = match method {
                        "workspace/workspaceFolders" => json!({"result":[{"uri":self.root_uri,"name":"workspace"}]}),
                        "workspace/configuration" => {
                            let n = p["params"]["items"].as_array().map_or(0,Vec::len);
                            if n > 128 { json!({"error":{"code":-32602,"message":"Configuration request too large"}}) }
                            else { json!({"result":vec![Value::Null;n]}) }
                        }
                        "workspace/applyEdit" => json!({"result":{"applied":false,"failureReason":"Read-only client"}}),
                        _ => json!({"error":{"code":-32601,"message":"Read-only client: method not supported"}}),
                    };
                    let mut response = json!({"jsonrpc":"2.0","id":server_id});
                    response.as_object_mut().unwrap().extend(result.as_object().unwrap().clone());
                    send_packet(&mut self.writer,response).await?;
                }
                continue;
            }
            if p["id"].as_u64() == Some(id) {
                if p.get("error").is_some_and(|e| !e.is_null()) {
                    let detail:String=text_part(&p["error"]["message"]).chars().take(500).collect();
                    return Err(format!("LSP 请求 {method} 失败（错误码 {}）{detail}",p["error"]["code"].as_i64().unwrap_or(-1)));
                }
                return p.get("result").cloned().ok_or("LSP 响应缺少 result".into());
            }
        }
    }
}

async fn protocol<R:AsyncRead+Unpin,W:AsyncWrite+Unpin>(
    c: &mut Client<R,W>, server: &Server, uri: &str, text: &str, operation: &str, pos: Option<Value>,
) -> Result<Value,String> {
    let mut params = json!({
        "processId":std::process::id(),"rootUri":c.root_uri,
        "workspaceFolders":[{"uri":c.root_uri,"name":"workspace"}],
        "capabilities":{"general":{"positionEncodings":["utf-16"]},
            "workspace":{"configuration":true,"workspaceFolders":true,"applyEdit":false},
            "textDocument":{"definition":{"linkSupport":true},"documentSymbol":{"hierarchicalDocumentSymbolSupport":true}}}
    });
    // A short-lived TypeScript server must not answer from the syntax worker
    // before imported symbols have been resolved.
    if Path::new(&server.program).file_stem().and_then(|s|s.to_str())
        .is_some_and(|s|s.eq_ignore_ascii_case("typescript-language-server")) {
        params["initializationOptions"]=json!({"tsserver":{"useSyntaxServer":"never"}});
    }
    let init=c.request("initialize",params).await?;
    let caps=&init["capabilities"];
    if !caps.is_object() { return Err("LSP initialize 缺少 capabilities".into()); }
    if caps["positionEncoding"].as_str().is_some_and(|v| v != "utf-16") {
        return Err("服务器未协商 UTF-16 位置编码".into());
    }
    c.notify("initialized",json!({})).await?;
    let result=async {
        if operation=="initialize" {
            let providers=["definitionProvider","referencesProvider","hoverProvider","documentSymbolProvider"]
                .into_iter().filter(|k|!caps[*k].is_null() && caps[*k]!=false).collect::<Vec<_>>();
            return Ok(json!({"name":init["serverInfo"]["name"],"version":init["serverInfo"]["version"],"providers":providers}));
        }
        c.notify("textDocument/didOpen",json!({"textDocument":{"uri":uri,"languageId":server.language,"version":1,"text":text}})).await?;
        let (method, mut params)=match operation {
            "definition"=>("textDocument/definition",json!({"textDocument":{"uri":uri},"position":pos})),
            "references"=>("textDocument/references",json!({"textDocument":{"uri":uri},"position":pos,"context":{"includeDeclaration":true}})),
            "hover"=>("textDocument/hover",json!({"textDocument":{"uri":uri},"position":pos})),
            _=>("textDocument/documentSymbol",json!({"textDocument":{"uri":uri}})),
        };
        if operation=="document_symbols" { params.as_object_mut().unwrap().remove("position"); }
        let res=c.request(method,params).await;
        let _=c.notify("textDocument/didClose",json!({"textDocument":{"uri":uri}})).await;
        res
    }.await;
    // Normal shutdown handshake; on any unresponsive transport the outer
    // timeout drops both the child and its process-tree owner.
    let _=timeout(Duration::from_secs(3),async {
        c.request("shutdown",Value::Null).await?;
        c.notify("exit",Value::Null).await
    }).await;
    result
}

fn range(v: &Value) -> Option<Value> {
    let point=|p:&Value| Some(json!({"line":p["line"].as_u64().filter(|n|*n<=u32::MAX as u64)?,
        "character":p["character"].as_u64().filter(|n|*n<=u32::MAX as u64)?}));
    Some(json!({"start":point(&v["start"])?,"end":point(&v["end"])?}))
}
fn output_path(cwd: &str, path: &Path) -> String {
    let root = std::fs::canonicalize(cwd).unwrap_or_else(|_| PathBuf::from(cwd));
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    match real.strip_prefix(&root) {
        Ok(relative) => relative.to_string_lossy().into_owned(),
        Err(_) => command_cwd(&real.to_string_lossy()).to_string_lossy().into_owned(),
    }
}
fn location(cwd:&str,v:&Value) -> Option<Value> {
    let uri=v["uri"].as_str().or_else(||v["targetUri"].as_str())?;
    let url=Url::parse(uri).ok()?;
    if url.scheme() != "file" || url.query().is_some() || url.fragment().is_some() { return None; }
    let path=url.to_file_path().ok()?;
    let range=range(v.get("targetSelectionRange").or_else(||v.get("range"))?)?;
    Some(json!({"path":output_path(cwd,&path),"range":range}))
}

fn text_part(v:&Value)->String {
    let s=v.as_str().or_else(||v["value"].as_str()).unwrap_or("");
    s.chars().filter(|c| !c.is_control() || matches!(c,'\n'|'\t')).take(4000).collect()
}
fn result_value(cwd:&str,path:&Path,operation:&str,raw:Value)->Value {
    let mut items=Vec::new();
    let mut omitted=0usize;
    if operation=="hover" {
        let contents=&raw["contents"];
        let text=if let Some(a)=contents.as_array() {
            a.iter().take(8).map(text_part).collect::<Vec<_>>().join("\n")
        } else { text_part(contents) };
        return json!({"operation":operation,"position_encoding":"utf-16","contents":text.chars().take(8000).collect::<String>(),"range":range(&raw["range"])});
    }
    if operation=="document_symbols" {
        // Flatten symbols to a bounded list with depth, preserving navigation.
        fn add(cwd:&str,path:&Path,v:&Value,depth:u32,items:&mut Vec<Value>,omitted:&mut usize,visited:&mut usize) {
            if *visited>=256 || items.len()>=MAX_ITEMS || depth>12 { *omitted+=1; return; }
            *visited+=1;
            let loc=if v.get("location").is_some() { location(cwd,&v["location"]) }
                else { range(&v["selectionRange"]).map(|r|json!({"path":output_path(cwd,path),"range":r})) };
            if let (Some(loc),Some(name),Some(kind))=(loc,v["name"].as_str(),v["kind"].as_u64()) {
                items.push(json!({"name":name.chars().take(160).collect::<String>(),"kind":kind,"depth":depth,"location":loc}));
            } else { *omitted+=1; }
            if let Some(children)=v["children"].as_array() {
                for child in children { add(cwd,path,child,depth+1,items,omitted,visited); }
            }
        }
        let mut visited=0;
        if let Some(list)=raw.as_array() { for entry in list { add(cwd,path,entry,0,&mut items,&mut omitted,&mut visited); } }
    } else {
        let list=if raw.is_null(){vec![]} else if let Some(a)=raw.as_array(){a.iter().collect()}else{vec![&raw]};
        for (index,v) in list.into_iter().enumerate() {
            if index<256 && items.len()<MAX_ITEMS { if let Some(loc)=location(cwd,v) {items.push(loc);continue;} }
            omitted+=1;
        }
    }
    // Stay beneath the native tool result budget without cutting JSON or
    // individual path/range identities.
    while serde_json::to_string(&items).map_or(usize::MAX, |s|s.chars().count())>16_000 {
        if items.pop().is_none() { break; }
        omitted+=1;
    }
    json!({"operation":operation,"position_encoding":"utf-16","items":items,"omitted_or_truncated":omitted})
}

pub(super) async fn query(cwd:&str, config:&str,args:Value)->Result<Value,String> {
    query_document(cwd,config,args,None).await
}

async fn query_document(cwd:&str,config:&str,args:Value,buffer:Option<String>)->Result<Value,String>{
    if !args.is_object() { return Err("LSP 参数必须是对象".into()); }
    let op=args["operation"].as_str().filter(|s|matches!(*s,"definition"|"references"|"hover"|"document_symbols")).ok_or("不支持的 LSP 查询")?;
    let root = std::fs::canonicalize(cwd).map_err(|_| "当前项目目录不存在")?;
    if !root.is_dir() { return Err("当前项目不是目录".into()); }
    let cwd = root.to_str().ok_or("无法解析项目路径")?;
    let path=document(cwd,args["path"].as_str().ok_or("缺少 path")?)?;
    let server=configured_server(config,cwd,&path)?;
    // Agent queries read the actual file. Only a visible editor supplies a buffer.
    let text=if let Some(text)=buffer {
        if text.len()>MAX_FRAME {return Err("LSP 文档超过协议帧大小".into());}
        text
    } else {
        let mut file=tokio::fs::File::open(&path).await.map_err(|_|"无法读取 LSP 文档")?.take((MAX_FRAME+1) as u64);
        let mut bytes=Vec::new();
        file.read_to_end(&mut bytes).await.map_err(|_|"无法读取 LSP 文档")?;
        if bytes.len()>MAX_FRAME {return Err("LSP 文档超过协议帧大小".into());}
        String::from_utf8(bytes).map_err(|_|"LSP 文档必须是 UTF-8")?
    };
    let pos=if op=="document_symbols" {None}else{Some(position(&text,&args)?)};
    let uri=file_uri(&path)?;
    let raw=execute(cwd,&server,&uri,&text,op,pos).await?;
    Ok(result_value(cwd,&path,op,raw))
}

async fn execute(cwd:&str,server:&Server,uri:&str,text:&str,op:&str,pos:Option<Value>)->Result<Value,String>{
    let root_uri=file_uri(Path::new(cwd))?;
    let stderr=if op=="initialize" {Stdio::piped()} else {Stdio::null()};
    let mut cmd=Command::new(command_cwd(&server.program));
    cmd.args(&server.args).current_dir(command_cwd(cwd))
        .env_remove("ASTRISM_MCP_TOKEN").env_remove("ASTRISM_MCP_URL").env_remove("ASTRISM_SESSION_ID")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(stderr).kill_on_drop(true);
    #[cfg(windows)] {cmd.creation_flags(0x0800_0000);}
    #[cfg(unix)] {cmd.process_group(0);}
    let mut child=cmd.spawn().map_err(|err| format!("无法启动 LSP 服务器 {}: {err}", server.program))?;
    let _tree=crate::commands::herdr::LspProcessTree::attach(&child)?;
    let stdin=child.stdin.take().ok_or("LSP 缺少 stdin")?;
    let stdout=child.stdout.take().ok_or("LSP 缺少 stdout")?;
    let mut client=Client{reader:BufReader::new(stdout),writer:stdin,next_id:0,root_uri};
    let stderr=child.stderr.take();
    let session=async {
        let res=protocol(&mut client,server,uri,text,op,pos).await;
        drop(client);
        if timeout(Duration::from_secs(2),child.wait()).await.is_err() {let _=child.start_kill();}
        res
    };
    // Only the explicit local probe gets launch diagnostics. Drain concurrently
    // to avoid blocking a noisy launcher or returning its output to an Agent.
    let Some(mut stderr)=stderr else {return session.await};
    let mut details=Vec::new();
    let drain=async {
        let _=(&mut stderr).take(4096).read_to_end(&mut details).await;
        let _=tokio::io::copy(&mut stderr,&mut tokio::io::sink()).await;
    };
    tokio::pin!(session);
    let result=tokio::select! {
        biased;
        _=drain=>session.await,
        res=&mut session=>res,
    };
    result.map_err(|err| {
        let text=String::from_utf8_lossy(&details);
        let detail=text.split_whitespace().collect::<Vec<_>>().join(" ");
        if detail.is_empty(){err}else{format!("{err} · {}",detail.chars().take(500).collect::<String>())}
    })
}

/// Stella's diagnostic uses the same launcher discovery and initialize
/// request as the project's one-click LSP configuration interface.
pub(crate) async fn inspect_status(
    state: &crate::models::AppState,
    root: PathBuf,
    probe_extension: Option<String>,
) -> Result<Value, String> {
    let config = state.config.read().await.plugins.agent_config("native").setting_str("lsp_servers").to_string();
    let scan_root = root.clone();
    let scan_config = config.clone();
    let report = tokio::task::spawn_blocking(move || discovery::report(&scan_root, &scan_config))
        .await.map_err(|e| e.to_string())??;
    let mut result = json!({
        "project": command_cwd(&root.to_string_lossy()),
        "rows": report["rows"],
        "other": report["other"],
        "partial": report["partial"],
    });
    if let Some(ext) = probe_extension.filter(|s| !s.trim().is_empty()) {
        let cwd = root.to_str().ok_or("无效的工作目录")?;
        let extension = ext.trim().trim_start_matches('.');
        let probe = match configured_server(&config, cwd, Path::new(&format!("file.{extension}"))) {
            Ok(server) => execute(cwd, &server, "", "", "initialize", None).await,
            Err(err) => Err(err),
        };
        result["probe"] = match probe {
            Ok(value) => json!({"extension": extension, "result": value}),
            Err(err) => json!({"extension": extension, "error": err}),
        };
    }
    Ok(result)
}

#[tauri::command]
pub async fn project_lsp_discover(state: tauri::State<'_,crate::models::AppState>,token:String)->Result<Value,String>{
    let config=state.config.read().await.plugins.agent_config("native").setting_str("lsp_servers").to_string();
    tokio::task::spawn_blocking(move||{
        let root=crate::commands::project_files::project_path(&token,"")?;
        discovery::report(&root,&config)
    }).await.map_err(|e|e.to_string())?
}

#[tauri::command]
pub async fn project_lsp_query(state: tauri::State<'_,crate::models::AppState>,token:String,mut args:Value)->Result<Value,String>{
    let config=state.config.read().await.plugins.agent_config("native").setting_str("lsp_servers").to_string();
    let root=crate::commands::project_files::project_path(&token,"")?;
    let cwd=root.to_str().ok_or("无效的工作目录")?;
    if args["operation"]=="initialize" {
        let ext=args["extension"].as_str().ok_or("缺少扩展名")?;
        let server=configured_server(&config,cwd,Path::new(&format!("file.{ext}")))?;
        return execute(cwd,&server,"","","initialize",None).await;
    }
    let relative=args["path"].as_str().ok_or("请指定源码文件")?;
    let path=crate::commands::project_files::project_path(&token,relative)?;
    if !path.is_file(){return Err("请选择项目内的源码文件".into());}
    let buffer=args.as_object_mut().and_then(|obj|obj.remove("text")).and_then(|value|match value {
        Value::String(s)=>Some(s),_=>None,
    });
    query_document(cwd,&config,args,buffer).await
}

//! Native, stdio-only LSP client. No model-selected executable, automatic
//! discovery/install, project configuration, workspace edits or server commands.
use super::{base_tools, ensure_trusted_root, target_path};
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
#[serde(deny_unknown_fields)]
struct Server {
    language: String,
    extensions: Vec<String>,
    workspace: String,
    program: String,
    #[serde(default)]
    args: Vec<String>,
}

fn servers(raw: &str) -> Result<Vec<Server>, String> {
    if raw.trim().is_empty() { return Ok(vec![]); }
    if raw.len() > 32 * 1024 { return Err("LSP 配置过长".into()); }
    let entries: Vec<Server> = serde_json::from_str(raw).map_err(|_| "LSP 配置必须是语言服务器 JSON 数组".to_string())?;
    if entries.len() > 32 { return Err("LSP 配置最多包含 32 条服务器记录".into()); }
    for s in &entries {
        let p = Path::new(&s.program);
        let w = Path::new(&s.workspace);
        let valid_id = |s: &str| !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '.'));
        if !valid_id(&s.language) || s.extensions.is_empty() || s.extensions.len() > 24
            || s.extensions.iter().any(|e| !valid_id(e) || e.starts_with('.'))
            || !p.is_absolute() || !w.is_absolute()
            || s.program.chars().any(char::is_control) || s.workspace.chars().any(char::is_control)
            || s.args.len() > 64 || s.args.iter().any(|a| a.len() > 4096 || a.chars().any(char::is_control))
        { return Err("LSP 配置需包含 language、extensions（无前导点）、绝对 workspace/program 和 argv 数组".into()); }
        #[cfg(windows)]
        if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
            return Err("Windows LSP program 必须是实际 .exe（不能使用 .cmd/.bat 或 Shell 包装）".into());
        }
    }
    Ok(entries)
}
pub(crate) fn normalize_config(raw: &str) -> Result<String, String> {
    let mut entries = servers(raw)?;
    for server in &mut entries {
        let workspace = base_tools::validate_safe_path(&server.workspace, false, true)?;
        let exe = checked_executable(&server.program,&workspace)?;
        server.workspace = workspace.to_string_lossy().into_owned();
        server.program = exe.to_string_lossy().into_owned();
    }
    if entries.is_empty() { Ok(String::new()) }
    else { serde_json::to_string(&entries).map_err(|_| "无法编码 LSP 配置".into()) }
}

pub(super) fn definition() -> Value {
    json!({"type":"function","function":{
        "name":"lsp_query", "description":"用用户已配置的本机 LSP 查询当前工作树的代码语义。definition 跳定义、references 查引用、hover 查看类型/文档、document_symbols 枚举文件符号。path 为工作树内已有源文件。line/character 从 0 开始，character 是 UTF-16 码元，不是 UTF-8 字节；document_symbols 不需要位置。不自动安装或选择服务器，不修改文件。",
        "parameters":{"type":"object","additionalProperties":false,
        "required":["operation","path"],"properties":{
            "operation":{"type":"string","enum":["definition","references","hover","document_symbols"]},
            "path":{"type":"string"},"line":{"type":"integer","minimum":0},
            "character":{"type":"integer","minimum":0}
        }}
    }})
}

fn document(cwd: &str, raw: &str) -> Result<PathBuf, String> {
    let lexical = target_path(cwd, raw)?;
    let real = base_tools::validate_safe_path(&lexical.to_string_lossy(), true, false)?;
    if !real.starts_with(Path::new(cwd)) { return Err("LSP 文档不在当前工作树内".into()); }
    if real.strip_prefix(cwd).ok().is_some_and(|p| p.components().any(|c| c.as_os_str().eq_ignore_ascii_case(".git"))) {
        return Err("LSP 不读取 Git 内部文件".into());
    }
    Ok(real)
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
pub(super) fn available(raw:&str, cwd:&str)->bool {
    servers(raw).is_ok_and(|entries|entries.iter().any(|s| {
        std::fs::canonicalize(&s.workspace).is_ok_and(|root| root == Path::new(cwd))
            && checked_executable(&s.program, Path::new(cwd)).is_ok()
    }))
}

fn configured_server(raw: &str, cwd: &str, file: &Path) -> Result<Server, String> {
    let ext = file.extension().and_then(|s| s.to_str()).unwrap_or("");
    let mut choices = servers(raw)?.into_iter().filter(|s| {
        s.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext))
        && std::fs::canonicalize(&s.workspace).is_ok_and(|root| root == Path::new(cwd))
    });
    let chosen = choices.next().ok_or("未配置此工作树与文件扩展名的 LSP。请在 Aureole 插件设置的 LSP 服务器 JSON 中填写已安装的可信服务器和该工作树。")?;
    if choices.next().is_some() { return Err("有多条 LSP 服务器配置匹配，请保留唯一一条".into()); }
    let exe = checked_executable(&chosen.program, Path::new(cwd))?;
    Ok(Server { program:exe.to_string_lossy().into_owned(), ..chosen })
}
fn checked_executable(program:&str, workspace:&Path) -> Result<PathBuf,String> {
    let exe = std::fs::canonicalize(program).map_err(|_| "配置的 LSP 可执行文件不存在")?;
    let stem=exe.file_stem().and_then(|s|s.to_str()).unwrap_or("").to_ascii_lowercase();
    if !exe.is_file() || exe.starts_with(workspace)
        || matches!(stem.as_str(),"cmd"|"powershell"|"pwsh"|"sh"|"bash"|"zsh"|"fish"|"dash"|"env"|"busybox") {
        return Err("LSP 必须是工作树之外的已安装可信程序，禁止 Shell 和项目内服务器".into());
    }
    // Windows resolves executable symlinks; also check the target extension.
    #[cfg(windows)]
    if !exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) { return Err("LSP 可执行文件必须是 .exe".into()); }
    Ok(exe)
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
                    return Err(format!("LSP 请求 {method} 失败（错误码 {}）",p["error"]["code"].as_i64().unwrap_or(-1)));
                }
                return p.get("result").cloned().ok_or("LSP 响应缺少 result".into());
            }
        }
    }
}

fn capability(caps: &Value, operation: &str) -> bool {
    let key = match operation {"definition"=>"definitionProvider","references"=>"referencesProvider","hover"=>"hoverProvider",_=>"documentSymbolProvider"};
    caps[key] == true || caps[key].is_object()
}
async fn protocol<R:AsyncRead+Unpin,W:AsyncWrite+Unpin>(
    c: &mut Client<R,W>, server: &Server, uri: &str, text: &str, operation: &str, pos: Option<Value>,
) -> Result<Value,String> {
    let init = c.request("initialize",json!({
        "processId":std::process::id(),"rootUri":c.root_uri,
        "workspaceFolders":[{"uri":c.root_uri,"name":"workspace"}],
        "capabilities":{"general":{"positionEncodings":["utf-16"]},
            "workspace":{"configuration":true,"workspaceFolders":true,"applyEdit":false},
            "textDocument":{"definition":{"linkSupport":true},"documentSymbol":{"hierarchicalDocumentSymbolSupport":true}}}
    })).await?;
    let caps=&init["capabilities"];
    if !caps.is_object() { return Err("LSP initialize 缺少 capabilities".into()); }
    if caps["positionEncoding"].as_str().is_some_and(|v| v != "utf-16") {
        return Err("服务器未协商 UTF-16 位置编码".into());
    }
    c.notify("initialized",json!({})).await?;
    let result=async {
        if !capability(caps,operation) { return Err("配置的 LSP 服务器不支持该查询".into()); }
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
fn location(cwd:&str,v:&Value) -> Option<Value> {
    let uri=v["uri"].as_str().or_else(||v["targetUri"].as_str())?;
    let url=Url::parse(uri).ok()?;
    if url.scheme() != "file" || url.query().is_some() || url.fragment().is_some() { return None; }
    let path=url.to_file_path().ok()?;
    let p=document(cwd,path.to_str()?).ok()?;
    let range=range(v.get("targetSelectionRange").or_else(||v.get("range"))?)?;
    Some(json!({"path":p.strip_prefix(cwd).ok()?.to_string_lossy(),"range":range}))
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
                else { range(&v["selectionRange"]).map(|r|json!({"path":path.strip_prefix(cwd).ok().map(|p|p.to_string_lossy()),"range":r})) };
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
    let obj=args.as_object().ok_or("LSP 参数必须是对象")?;
    if obj.keys().any(|k|!matches!(k.as_str(),"operation"|"path"|"line"|"character")) { return Err("LSP 不接受用户配置以外的启动参数".into()); }
    let op=args["operation"].as_str().filter(|s|matches!(*s,"definition"|"references"|"hover"|"document_symbols")).ok_or("不支持的 LSP 查询")?;
    ensure_trusted_root(cwd)?;
    let path=document(cwd,args["path"].as_str().ok_or("缺少 path")?)?;
    let server=configured_server(config,cwd,&path)?;
    let mut file=tokio::fs::File::open(&path).await.map_err(|_|"无法读取 LSP 文档")?.take((MAX_FRAME+1) as u64);
    let mut bytes=Vec::new();
    file.read_to_end(&mut bytes).await.map_err(|_|"无法读取 LSP 文档")?;
    if bytes.len()>MAX_FRAME {return Err("LSP 文档超过协议帧大小".into());}
    let text=String::from_utf8(bytes).map_err(|_|"LSP 文档必须是 UTF-8")?;
    let pos=if op=="document_symbols" {None}else{Some(position(&text,&args)?)};
    let root_uri=file_uri(Path::new(cwd))?;
    let uri=file_uri(&path)?;
    // Recheck the project and explicit installed server before spawning.
    ensure_trusted_root(cwd)?;
    let mut cmd=Command::new(&server.program);
    cmd.args(&server.args).current_dir(cwd)
        .env_remove("ASTRISM_MCP_TOKEN").env_remove("ASTRISM_MCP_URL").env_remove("ASTRISM_SESSION_ID")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)] {cmd.creation_flags(0x0800_0000);}
    #[cfg(unix)] {cmd.process_group(0);}
    let mut child=cmd.spawn().map_err(|_|"无法启动已配置的 LSP 服务器")?;
    let _tree=crate::commands::herdr::LspProcessTree::attach(&child)?;
    let stdin=child.stdin.take().ok_or("LSP 缺少 stdin")?;
    let stdout=child.stdout.take().ok_or("LSP 缺少 stdout")?;
    let mut client=Client{reader:BufReader::new(stdout),writer:stdin,next_id:0,root_uri};
    let res=protocol(&mut client,&server,&uri,&text,op,pos).await;
    drop(client);
    if timeout(Duration::from_secs(2),child.wait()).await.is_err() { let _=child.start_kill(); }
    Ok(result_value(cwd,&path,op,res?))
}

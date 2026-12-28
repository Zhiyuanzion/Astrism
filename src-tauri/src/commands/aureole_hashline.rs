//! Project-local, revision-bound hashline reads and edits for the built-in agent.
//! No fuzzy matching: anchors refer to exact 1-based lines of one byte snapshot.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

const MAX_PAGE_LINES: usize = 300;
const MAX_PAGE_BYTES: usize = 20_000;

pub(super) const INSTRUCTION: &str = "修改文件时先用 read_file 获取 revision 与行锚点（行号:哈希），再调用 write_file mode=edit。所有编辑基于同一 revision、同一原始行号；不要猜测或复用过期哈希。若文件已变化，重新读取后才能请求新的审批。创建新文件用 mode=create；写入大文件时可用 mode=create 创建首块，再用 mode=append 基于最新 revision 分块追加。";

pub(super) fn read_definition() -> Value {
    json!({"type":"function","function":{
        "name":"read_file",
        "description":"读取工作区 UTF-8 文本的一页 Hashline，每行格式 行号:哈希|原文（行号从 1 开始，哈希为 SHA-256 前 16 个十六进制字符，不包括行尾）。返回整个文件 revision，写入时须原样使用。next_line 非空则继续分页，可传 revision 避免混读文件版本。",
        "parameters":{"type":"object","properties":{
            "path":{"type":"string"},
            "start_line":{"type":"integer","minimum":1},
            "end_line":{"type":"integer","minimum":1},
            "revision":{"type":"string","description":"可选；前一页返回的完整 SHA-256 revision。"}
        },"required":["path"],"additionalProperties":false}
    }})
}

pub(super) fn write_definition() -> Value {
    json!({"type":"function","function":{
        "name":"write_file",
        "description":"逐次审批创建新文件、分块追加大文件，或基于 read_file revision 局部编辑现有 UTF-8 文件。mode=create: content 为新文件原文，不覆盖。mode=append: 基于 revision 向现有文件末尾分块追加 content，返回新 revision 以便继续分块写入。mode=edit: 提供 revision 和 edits；replace/delete 用 start、可选 end（含首尾）；insert_before/insert_after 用 start；insert_empty 仅空文件，不传锚点。lines 是新行数组，不含换行符；哈希锚点必须原样复制，所有操作针对原始快照，互不冲突。保留现有 LF/CRLF 和文件末尾换行习惯（空文件默认 LF 且末尾换行），可显式指定 final_newline；末行为空行时必须有换行符。出错时不执行任何编辑。",
        "parameters":{"type":"object","properties":{
            "path":{"type":"string"},
            "mode":{"type":"string","enum":["create","edit","append"]},
            "content":{"type":"string","description":"create 或 append 模式写入的文本内容"},
            "revision":{"type":"string","description":"edit 或 append 模式，前一次 read_file/write_file 返回的完整 revision"},
            "edits":{"type":"array","minItems":1,"items":{
                "type":"object","properties":{
                    "op":{"type":"string","enum":["replace","delete","insert_before","insert_after","insert_empty"]},
                    "start":{"type":"string","description":"起始锚点（行号:哈希，不含 |原文）"},
                    "end":{"type":"string","description":"replace/delete 的可选结束锚点（含首尾）"},
                    "lines":{"type":"array","items":{"type":"string"},"description":"替换或插入的新行；每项不含 CR 或 LF"}
                },"required":["op"],"additionalProperties":false
            }},
            "final_newline":{"type":"boolean","description":"仅 edit，可选：明确指定非空文件是否以换行符结尾"}
        },"required":["path","mode"],"additionalProperties":false}
    }})
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn anchor(index: usize, text: &str) -> String {
    format!("{}:{}", index + 1, &sha256(text.as_bytes())[..16])
}

fn valid_text(bytes: &[u8]) -> Result<&str, String> {
    if bytes.contains(&0) { return Err("不支持二进制文件".into()); }
    let text = std::str::from_utf8(bytes).map_err(|_| "Hashline 仅支持合法 UTF-8".to_string())?;
    // LF and CRLF are supported; reject lone CR rather than silently changing
    // the interpretation (or normalizing an unsupported line ending).
    if text.as_bytes().iter().enumerate().any(|(i, b)| *b == b'\r' && text.as_bytes().get(i+1) != Some(&b'\n')) {
        return Err("不支持单独 CR 行尾；请先转为 LF 或 CRLF".into());
    }
    Ok(text)
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let mut file = File::open(path).map_err(|e| format!("打开文件失败: {e}"))?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() { return Err("需要普通文本文件".into()); }
    let mut bytes = Vec::new();
    bytes.try_reserve(usize::try_from(metadata.len()).map_err(|_| "文件过大")?)
        .map_err(|_| "可用内存不足，无法读取文件")?;
    file.read_to_end(&mut bytes).map_err(|e| format!("读取文件失败: {e}"))?;
    valid_text(&bytes)?;
    Ok(bytes)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Line {
    text: String,
    eol: &'static str,
}

fn split(text: &str) -> Vec<Line> {
    text.split_inclusive('\n').map(|s| {
        let (text, eol) = if let Some(t) = s.strip_suffix("\r\n") { (t, "\r\n") }
        else if let Some(t) = s.strip_suffix('\n') { (t, "\n") }
        else { (s, "") };
        Line { text: text.into(), eol }
    }).collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadArgs {
    path: String,
    start_line: Option<usize>,
    end_line: Option<usize>,
    revision: Option<String>,
}

#[derive(Serialize)]
struct Page<'a> {
    path: &'a str,
    revision: String,
    total_lines: usize,
    start_line: usize,
    end_line: Option<usize>,
    next_line: Option<usize>,
    final_newline: bool,
    truncated: bool,
    content: String,
}

fn sha256_file_stream(path: &Path) -> Result<(String, u64, bool), String> {
    let file = File::open(path).map_err(|e| format!("打开文件失败: {e}"))?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() { return Err("需要普通文本文件".into()); }
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut raw = Vec::new();
    let mut total_bytes = 0u64;
    let mut last_byte: Option<u8> = None;
    loop {
        raw.clear();
        let n = reader.read_until(b'\n', &mut raw).map_err(|e| format!("读取文件失败: {e}"))?;
        if n == 0 { break; }
        valid_text(&raw)?;
        hasher.update(&raw);
        total_bytes = total_bytes.saturating_add(n as u64);
        last_byte = raw.last().copied();
    }
    let rev = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok((rev, total_bytes, last_byte == Some(b'\n')))
}

pub(super) fn read(cwd: &str, args: Value) -> Result<String, String> {
    let args: ReadArgs = serde_json::from_value(args).map_err(|e| format!("Hashline 读取参数无效: {e}"))?;
    let target = super::target_path(cwd, &args.path)?;
    let path = super::base_tools::validate_safe_path(&target.to_string_lossy(), true, false)?;
    if !path.starts_with(Path::new(cwd)) { return Err("文件不在当前工作树内".into()); }
    let start = args.start_line.unwrap_or(1);
    let end = args.end_line.unwrap_or(start.saturating_add(199));
    if start == 0 || end < start {
        return Err("读取行范围无效或越界".into());
    }
    let capped_end = end.min(start.saturating_add(MAX_PAGE_LINES - 1));

    let file = File::open(&path).map_err(|e| format!("打开文件失败: {e}"))?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() { return Err("需要普通文本文件".into()); }
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut raw_line = Vec::new();
    let mut window: Vec<(usize, String)> = Vec::new();
    let mut total_lines = 0usize;
    let mut final_newline = false;
    loop {
        raw_line.clear();
        let n = reader.read_until(b'\n', &mut raw_line).map_err(|e| format!("读取文件失败: {e}"))?;
        if n == 0 { break; }
        let line_text = valid_text(&raw_line)?;
        hasher.update(&raw_line);
        total_lines += 1;
        final_newline = raw_line.ends_with(b"\n");
        if total_lines >= start && total_lines <= capped_end {
            let stripped = line_text
                .strip_suffix("\r\n")
                .or_else(|| line_text.strip_suffix('\n'))
                .unwrap_or(line_text);
            window.push((total_lines - 1, stripped.to_string()));
        }
    }
    let revision: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if args.revision.as_ref().is_some_and(|v| v != &revision) {
        return Err("文件 revision 已变化，请重新读取".into());
    }
    if start > total_lines.saturating_add(1) {
        return Err("读取行范围无效或越界".into());
    }
    let path_display = path.to_string_lossy();
    let mut page = Page {
        path: &path_display, revision, total_lines,
        start_line: start, end_line: None,
        next_line: if start <= total_lines { Some(start) } else { None },
        final_newline, truncated: start <= total_lines,
        content: String::new(),
    };
    // Add only complete lines and complete anchors. Bound the encoded JSON
    // (including escaping), not the raw text; never clip an anchor or line.
    for (i, text) in &window {
        let before = page.content.len();
        if before != 0 { page.content.push('\n'); }
        page.content.push_str(&anchor(*i, text));
        page.content.push('|');
        page.content.push_str(text);
        page.end_line = Some(i + 1);
        page.next_line = (i + 1 < total_lines).then_some(i + 2);
        page.truncated = page.next_line.is_some();
        if serde_json::to_string(&page).map_err(|e| e.to_string())?.len() > MAX_PAGE_BYTES {
            if before == 0 {
                // Single minified/blob line exceeds page budget: return a
                // bounded preview so Aureole can inspect and page past it.
                let prefix_budget = MAX_PAGE_BYTES / 3;
                let mut preview = String::new();
                for ch in text.chars() {
                    if preview.len() + ch.len_utf8() > prefix_budget {
                        break;
                    }
                    preview.push(ch);
                }
                page.content = format!(
                    "{}|{}… [单行过长已截断，共 {} 字节，不可直接用此行锚点 edit]",
                    anchor(*i, text),
                    preview,
                    text.len()
                );
                page.end_line = Some(i + 1);
                page.next_line = (i + 1 < total_lines).then_some(i + 2);
                page.truncated = true;
                break;
            }
            page.content.truncate(before);
            page.end_line = Some(*i);
            page.next_line = Some(i + 1);
            page.truncated = true;
            break;
        }
    }
    let raw = serde_json::to_string(&page).map_err(|e| e.to_string())?;
    if raw.len() > MAX_PAGE_BYTES { return Err("文件路径或读取结果超出单页上限".into()); }
    Ok(raw)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    op: String,
    start: Option<String>,
    end: Option<String>,
    lines: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteArgs {
    path: String,
    mode: String,
    content: Option<String>,
    revision: Option<String>,
    edits: Option<Vec<Edit>>,
    final_newline: Option<bool>,
}

struct Resolved {
    start: usize,
    end: usize, // exclusive; equal to start for insertion
    replacement: Vec<Line>,
}

fn resolve_anchor(lines: &[Line], raw: Option<&str>) -> Result<usize, String> {
    let raw = raw.ok_or("缺少行锚点，请先 read_file")?;
    let (number, _) = raw.split_once(':').ok_or("行锚点格式无效")?;
    let i = number.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).ok_or("行锚点格式无效")?;
    let line = lines.get(i).ok_or("行锚点越界，请重新读取")?;
    if anchor(i, &line.text) != raw {
        return Err("行哈希失配，请重新读取；不会自动重定位".into());
    }
    Ok(i)
}

fn resolve_edits(bytes: &[u8], edits: Vec<Edit>, final_newline: Option<bool>) -> Result<(Vec<u8>, String), String> {
    if edits.is_empty() { return Err("需要至少一个编辑操作".into()); }
    let text = valid_text(bytes)?;
    let mut lines = split(text);
    let default_eol = lines.iter().find(|line| !line.eol.is_empty()).map(|line| line.eol).unwrap_or("\n");
    let keep_newline = final_newline.unwrap_or(text.is_empty() || text.ends_with('\n'));
    let mut resolved = Vec::with_capacity(edits.len());
    for edit in edits {
        let start_anchor = edit.start.as_deref();
        let end_anchor = edit.end.as_deref();
        let (start, end, eol) = match edit.op.as_str() {
            "insert_empty" if lines.is_empty() && start_anchor.is_none() && end_anchor.is_none() => (0, 0, default_eol),
            "replace" | "delete" => {
                let start = resolve_anchor(&lines, start_anchor)?;
                let end = match end_anchor {
                    None => start,
                    end => resolve_anchor(&lines, end)?,
                };
                if start > end { return Err("结束行必须不早于起始行".into()); }
                (start, end+1, if lines[start].eol.is_empty() { default_eol } else { lines[start].eol })
            }
            "insert_before" | "insert_after" if end_anchor.is_none() => {
                let i = resolve_anchor(&lines, start_anchor)?;
                let at = i + usize::from(edit.op == "insert_after");
                (at, at, if lines[i].eol.is_empty() { default_eol } else { lines[i].eol })
            }
            _ => return Err("未知或无效编辑操作；insert_empty 只适用于空文件，插入操作不能指定 end".into()),
        };
        let inserted = edit.lines.unwrap_or_default();
        if (edit.op == "delete" && !inserted.is_empty()) || (edit.op != "delete" && inserted.is_empty()) {
            return Err("delete 不需要 lines；replace/insert 需要至少一行（空行用空字符串）".into());
        }
        let mut replacement = Vec::with_capacity(inserted.len());
        for s in inserted {
            if s.contains(['\r','\n','\0']) { return Err("lines 的每项必须是一行 UTF-8 文本，不含 CR、LF 或 NUL".into()); }
            replacement.push(Line { text:s, eol });
        }
        // For a replacement's final line preserve the original range ending
        // style (including an unterminated EOF, resolved below).
        if end > start {
            if let Some(last) = replacement.last_mut() { last.eol = lines[end-1].eol; }
        }
        resolved.push(Resolved{start,end,replacement});
    }
    // Every anchor above has been resolved against the unchanged snapshot.
    // Overlapping ranges or inserts into a range/tied boundaries are rejected.
    resolved.sort_by_key(|r| (r.start, r.end));
    for pair in resolved.windows(2) {
        let (a,b) = (&pair[0],&pair[1]);
        if a.end > b.start || (a.end == b.start && (a.start == a.end || b.start == b.end)) {
            return Err("编辑范围或插入位置冲突；请合并为一个明确编辑".into());
        }
    }
    // Approval shows precisely the original affected rows, not just opaque
    // hashes; if this would exceed the approval budget, split the change.
    // Insertions include their boundary context; do not expose other rows.
    let mut before_rows = Vec::new();
    for r in &resolved {
        let (start, end) = if r.start == r.end {
            (r.start.saturating_sub(1), (r.start + 1).min(lines.len()))
        } else { (r.start, r.end) };
        for i in start..end {
            before_rows.push(format!("{}|{}", anchor(i,&lines[i].text), lines[i].text));
        }
    }
    for r in resolved.into_iter().rev() { lines.splice(r.start..r.end, r.replacement); }
    if !keep_newline && lines.last().is_some_and(|line|line.text.is_empty()) {
        return Err("无法表示无终止符的空末行；请明确指定 final_newline=true，或用 delete 删除原行".into());
    }
    let mut output = String::new();
    for (i,line) in lines.iter().enumerate() {
        output.push_str(&line.text);
        if i+1 < lines.len() || keep_newline {
            output.push_str(if line.eol.is_empty() {default_eol} else {line.eol});
        }
    }
    Ok((output.into_bytes(), before_rows.join("\n")))
}

#[cfg(test)]
fn apply_edits(bytes: &[u8], edits: Vec<Edit>, final_newline: Option<bool>) -> Result<Vec<u8>, String> {
    resolve_edits(bytes, edits, final_newline).map(|(output, _)|output)
}

#[derive(PartialEq, Eq)]
enum PreparedBody {
    Full { before: Option<Vec<u8>>, after: Vec<u8> },
    Append { before_revision: String, chunk: Vec<u8> },
}

pub(super) struct Prepared {
    path: PathBuf,
    body: PreparedBody,
    pub(super) detail: String,
}

fn snapshot(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() || !m.is_file() => Err("不允许操作链接或非普通文件".into()),
        Ok(_) => read_bytes(path).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("无法读取原文件状态: {e}")),
    }
}

pub(super) fn prepare(cwd: &str, raw: &Value) -> Result<Prepared, String> {
    let args: WriteArgs = serde_json::from_value(raw.clone()).map_err(|e|format!("Hashline 写入参数无效: {e}"))?;
    let path = super::file_for_write(cwd, &args.path)?;
    if !path.starts_with(Path::new(cwd)) { return Err("目标文件不在当前工作树".into()); }
    if args.mode == "append" {
        if args.edits.is_some() || args.final_newline.is_some() {
            return Err("append 仅接受 path/mode/revision/content".into());
        }
        let revision = args.revision.ok_or("append 缺少 revision，请先 read_file 或使用上次写入返回的 revision")?;
        let content = args.content.ok_or("append 缺少 content")?;
        if content.is_empty() { return Err("append 内容不能为空".into()); }
        valid_text(content.as_bytes())?;
        let meta = fs::symlink_metadata(&path).map_err(|e| format!("无法读取原文件状态: {e}"))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err("不允许操作链接或非普通文件".into());
        }
        let (current_rev, current_bytes, _) = sha256_file_stream(&path)?;
        if revision != current_rev {
            return Err("文件 revision 已变化，请重新读取".into());
        }
        let detail = format!(
            "分块追加文件: {}\n原 revision: {}\n当前体积: {} 字节，追加: {} 字节\n\n{}",
            path.display(),
            revision,
            current_bytes,
            content.len(),
            content
        );
        return Ok(Prepared {
            path,
            body: PreparedBody::Append {
                before_revision: current_rev,
                chunk: content.into_bytes(),
            },
            detail,
        });
    }
    let before = snapshot(&path)?;
    let detail;
    let after = match args.mode.as_str() {
        "create" => {
            if before.is_some() { return Err("文件已存在，不能用 create 覆盖；请 read_file 后 edit 或 append".into()); }
            if args.revision.is_some() || args.edits.is_some() || args.final_newline.is_some() {
                return Err("create 仅接受 path/mode/content".into());
            }
            let content = args.content.ok_or("create 缺少 content")?;
            valid_text(content.as_bytes())?;
            detail = format!("新建文件: {}\n\n{}", path.display(), content);
            content.into_bytes()
        }
        "edit" => {
            let bytes = before.as_deref().ok_or("文件不存在，请使用 create")?;
            if args.content.is_some() { return Err("禁止整体 content 覆盖；请使用 edits".into()); }
            let revision = args.revision.ok_or("缺少 revision，请先 read_file")?;
            if revision != sha256(bytes) { return Err("文件 revision 已变化，请重新读取".into()); }
            let edits = args.edits.ok_or("缺少 edits")?;
            let changes = serde_json::to_string_pretty(&raw["edits"]).map_err(|e|e.to_string())?;
            let (after, originals) = resolve_edits(bytes, edits, args.final_newline)?;
            if after == bytes { return Err("编辑没有改变任何字节，未执行".into()); }
            detail = format!("局部编辑文件: {}\n原 revision: {}\n末尾换行: {}\n\n原行及插入位置上下文:\n{}\n\n编辑:\n{}", path.display(), revision, std::str::from_utf8(&after).is_ok_and(|s|s.ends_with('\n')), originals, changes);
            after
        }
        _ => return Err("mode 必须为 create、edit 或 append".into()),
    };
    Ok(Prepared { path, body: PreparedBody::Full { before, after }, detail })
}

pub(super) fn commit(cwd: &str, args: &Value, approved: Prepared) -> Result<Value,String> {
    // Serialize Aureole file commits across conversations. External processes
    // cannot be locked portably: repeat path and byte checks immediately before
    // same-directory rename; creation uses an atomic no-clobber operation.
    static WRITES: Mutex<()> = Mutex::new(());
    let _guard = WRITES.lock().map_err(|_| "写入锁异常")?;
    let fresh = prepare(cwd,args)?;
    if fresh.path != approved.path || fresh.body != approved.body {
        return Err("文件实际路径或内容在审批期间发生变化，未执行；请重新读取与审批".into());
    }
    let parent = approved.path.parent().ok_or("无效文件目录")?;
    if !parent.exists() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目标目录失败: {e}"))?;
    }
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e|format!("创建临时文件失败: {e}"))?;
    let (exists_before, written_bytes, new_revision) = match &approved.body {
        PreparedBody::Full { before, after } => {
            tmp.write_all(after).and_then(|()| tmp.as_file().sync_all()).map_err(|e|format!("写入临时文件失败: {e}"))?;
            (before.is_some(), after.len() as u64, sha256(after))
        }
        PreparedBody::Append { chunk, .. } => {
            let mut src = File::open(&approved.path).map_err(|e| format!("打开原文件失败: {e}"))?;
            let mut hasher = Sha256::new();
            let mut buf = [0u8; 32 * 1024];
            let mut total = 0u64;
            loop {
                let n = src.read(&mut buf).map_err(|e| format!("读取原文件失败: {e}"))?;
                if n == 0 { break; }
                hasher.update(&buf[..n]);
                tmp.write_all(&buf[..n]).map_err(|e| format!("写入临时文件失败: {e}"))?;
                total = total.saturating_add(n as u64);
            }
            hasher.update(chunk);
            tmp.write_all(chunk).and_then(|()| tmp.as_file().sync_all()).map_err(|e| format!("写入追加分块失败: {e}"))?;
            total = total.saturating_add(chunk.len() as u64);
            let rev: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
            (true, total, rev)
        }
    };
    // Preserve permissions when replacing a file (notably executable source
    // scripts). Never change permissions on the original during preparation.
    if exists_before {
        let mode = fs::metadata(&approved.path).map_err(|e|e.to_string())?.permissions();
        tmp.as_file().set_permissions(mode).map_err(|e|e.to_string())?;
    }
    let latest = prepare(cwd,args)?;
    if latest.path != approved.path || latest.body != approved.body {
        return Err("文件在写入前发生变化，未执行".into());
    }
    let saved = if exists_before { tmp.persist(&approved.path) } else { tmp.persist_noclobber(&approved.path) };
    saved.map_err(|e|format!("原子保存失败: {e}"))?;
    Ok(json!({"ok":true,"path":approved.path,"bytes":written_bytes,"revision":new_revision}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(n:usize,text:&str)->String { anchor(n-1,text) }
    fn edits(value:Value)->Vec<Edit> { serde_json::from_value(value).unwrap() }
    #[test]
    fn known_hashes_and_batch_range_edits_keep_line_endings() {
        assert_eq!(a(1,"abc"),"1:ba7816bf8f01cfea");
        assert_eq!(a(2,""),"2:e3b0c44298fc1c14");
        let input = b"abc\r\n\r\nthree\nfour";
        let got = apply_edits(input, edits(json!([
            {"op":"replace","start":a(1,"abc"),"lines":["one","two"]},
            {"op":"replace","start":a(3,"three"),"end":a(4,"four"),"lines":["last"]}
        ])),None).unwrap();
        assert_eq!(got,b"one\r\ntwo\r\n\r\nlast");
        assert_eq!(apply_edits(b"a\r\nb\r\n", edits(json!([{"op":"insert_after","start":a(2,"b"),"lines":["c"]}])),None).unwrap(),b"a\r\nb\r\nc\r\n");
        assert_eq!(apply_edits(b"x", edits(json!([{"op":"insert_after","start":a(1,"x"),"lines":["y"]}])),None).unwrap(),b"x\ny");
    }

    #[test]
    fn empty_and_final_newline_are_explicit() {
        assert!(split("").is_empty());
        assert_eq!(split("\n"),vec![Line{text:"".into(),eol:"\n"}]);
        assert_eq!(apply_edits(b"",edits(json!([{"op":"insert_empty","lines":["x",""]}])),None).unwrap(), b"x\n\n");
        assert_eq!(apply_edits(b"x\n",edits(json!([{"op":"delete","start":a(1,"x")}])),None).unwrap(),b"");
        assert_eq!(apply_edits(b"x\n",edits(json!([{"op":"replace","start":a(1,"x"),"lines":["y"]}])),Some(false)).unwrap(),b"y");
        assert!(apply_edits(b"x",edits(json!([{"op":"insert_after","start":a(1,"x"),"lines":[""]}])),None).is_err());
        assert_eq!(apply_edits(b"x",edits(json!([{"op":"insert_after","start":a(1,"x"),"lines":[""]}])),Some(true)).unwrap(),b"x\n\n");
    }

    #[test]
    fn stale_overlapping_or_invalid_anchors_fail_without_relocation() {
        let input = b"same\nsame\nthird\n";
        for batch in [
            json!([{"op":"delete","start":a(1,"third")}]),
            json!([{"op":"delete","start":a(4,"same")}]),
            json!([{"op":"delete","start":a(2,"same"),"end":a(1,"same")}]),
            json!([{"op":"delete","start":a(1,"same"),"end":a(2,"same")},{"op":"replace","start":a(2,"same"),"lines":["x"]}]),
            json!([{"op":"insert_before","start":a(2,"same"),"lines":["x"]},{"op":"insert_after","start":a(1,"same"),"lines":["y"]}]),
            json!([{"op":"replace","start":a(2,"same"),"lines":["x\ny"]}]),
        ] { assert!(apply_edits(input,edits(batch.clone()),None).is_err(),"{batch}"); }
        assert_eq!(apply_edits(input,edits(json!([{"op":"replace","start":a(2,"same"),"lines":["x"]}])),None).unwrap(),b"same\nx\nthird\n");
        assert!(valid_text(b"\xff").is_err());
        assert!(valid_text(b"x\0").is_err());
        assert!(valid_text(b"x\ry").is_err());
    }

    #[test]
    fn actual_read_prepare_commit_and_concurrent_updates() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let cwd = root.to_str().unwrap();
        let path = root.join("notes.txt");
        fs::write(&path,b"a\r\n\r\nlast").unwrap();
        let first:Value=serde_json::from_str(&read(cwd,json!({"path":"notes.txt","end_line":2})).unwrap()).unwrap();
        assert_eq!(first["content"],format!("{}|a\n{}|",a(1,"a"),a(2,"")));
        assert_eq!(first["next_line"],3);
        let second:Value=serde_json::from_str(&read(cwd,json!({"path":"notes.txt","start_line":3,"revision":first["revision"]})).unwrap()).unwrap();
        assert_eq!(second["content"],format!("{}|last",a(3,"last")));
        assert!(second["next_line"].is_null()); assert_eq!(second["final_newline"],false);
        let args=json!({"path":"notes.txt","mode":"edit","revision":first["revision"],"edits":[{"op":"replace","start":a(3,"last"),"lines":["new"]}]});
        let approved=prepare(cwd,&args).unwrap();
        assert!(approved.detail.contains(&format!("{}|last",a(3,"last"))));
        fs::write(&path,b"other\r\n\r\nlast").unwrap();
        assert!(commit(cwd,&args,approved).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"other\r\n\r\nlast");
        assert!(read(cwd,json!({"path":"notes.txt","revision":first["revision"]})).is_err());
        fs::write(&path,b"a\r\n\r\nlast").unwrap();
        let approved=prepare(cwd,&args).unwrap(); assert!(commit(cwd,&args,approved).is_ok());
        assert_eq!(fs::read(&path).unwrap(),b"a\r\n\r\nnew");
        let creation=json!({"path":"new.txt","mode":"create","content":"ok\n"});
        let approved=prepare(cwd,&creation).unwrap();
        fs::write(root.join("new.txt"),b"concurrent").unwrap();
        assert!(commit(cwd,&creation,approved).is_err());
        assert_eq!(fs::read(root.join("new.txt")).unwrap(),b"concurrent");
        fs::remove_file(root.join("new.txt")).unwrap();
        assert!(commit(cwd,&creation,prepare(cwd,&creation).unwrap()).is_ok());
        assert_eq!(fs::read(root.join("new.txt")).unwrap(),b"ok\n");
        for path in ["../escape.txt",".env",".git/config"] {
            assert!(prepare(cwd,&json!({"path":path,"mode":"create","content":"x"})).is_err());
        }
        #[cfg(unix)]
        {
            let outside=tempfile::tempdir().unwrap();
            let dest=outside.path().join("outside.txt");fs::write(&dest,b"safe").unwrap();
            std::os::unix::fs::symlink(&dest,root.join("escaping.txt")).unwrap();
            assert!(read(cwd,json!({"path":"escaping.txt"})).is_err());
            assert!(prepare(cwd,&json!({"path":"escaping.txt","mode":"create","content":"bad"})).is_err());
            fs::create_dir(root.join(".git")).unwrap();
            std::os::unix::fs::symlink(root.join(".git"),root.join("git-alias")).unwrap();
            assert!(prepare(cwd,&json!({"path":"git-alias/config","mode":"create","content":"bad"})).is_err());
        }
    }

    #[test]
    fn pagination_never_returns_partial_anchors() {
        let dir=tempfile::tempdir().unwrap();let root=dir.path().canonicalize().unwrap();let cwd=root.to_str().unwrap();
        let line="\"".repeat(1000);
        let text=(0..100).map(|_|format!("{line}\n")).collect::<String>();
        fs::write(root.join("long.txt"),text).unwrap();
        let raw=read(cwd,json!({"path":"long.txt","end_line":100})).unwrap();
        assert!(raw.len()<=MAX_PAGE_BYTES);
        let page:Value=serde_json::from_str(&raw).unwrap();
        let count=page["end_line"].as_u64().unwrap() as usize;
        assert!(count>0 && count<100);
        assert_eq!(page["next_line"],count+1);
        assert_eq!(page["content"].as_str().unwrap().lines().last().unwrap(),format!("{}|{line}",a(count,&line)));
    }

    #[test]
    fn chunked_append_verifies_revision_and_chains_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let cwd = root.to_str().unwrap();
        let create = json!({"path":"chunked.txt","mode":"create","content":"chunk-1\n"});
        let r1 = commit(cwd, &create, prepare(cwd, &create).unwrap()).unwrap();
        let rev1 = r1["revision"].as_str().unwrap().to_string();

        let append1 = json!({"path":"chunked.txt","mode":"append","revision":rev1,"content":"chunk-2\n"});
        let r2 = commit(cwd, &append1, prepare(cwd, &append1).unwrap()).unwrap();
        let rev2 = r2["revision"].as_str().unwrap().to_string();
        assert_ne!(rev1, rev2);
        assert_eq!(fs::read_to_string(root.join("chunked.txt")).unwrap(), "chunk-1\nchunk-2\n");

        // Stale revision must be rejected (concurrent modification check preserved).
        assert!(prepare(cwd, &append1).is_err());

        // Streaming read returns matching revision and lines.
        let page: Value = serde_json::from_str(&read(cwd, json!({"path":"chunked.txt","start_line":2,"revision":rev2})).unwrap()).unwrap();
        assert_eq!(page["total_lines"], 2);
        assert_eq!(page["content"], format!("{}|chunk-2", a(2, "chunk-2")));
    }

    #[test]
    fn create_in_missing_subdirs_and_read_minified_single_line() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let cwd = root.to_str().unwrap();

        // Creating a file inside nested missing directories succeeds cleanly.
        let nested = json!({"path":"a/b/c/new.txt","mode":"create","content":"hello\n"});
        let committed = commit(cwd, &nested, prepare(cwd, &nested).unwrap()).unwrap();
        assert_eq!(committed["ok"], true);
        assert_eq!(fs::read_to_string(root.join("a/b/c/new.txt")).unwrap(), "hello\n");

        // Still rejects escaping or .git nested paths.
        assert!(prepare(cwd, &json!({"path":".git/sub/x","mode":"create","content":"bad"})).is_err());

        // Minified >20KB single line does not error out; returns preview + next_line.
        let minified = format!("{}\nsecond-line\n", "x".repeat(MAX_PAGE_BYTES + 2048));
        fs::write(root.join("min.js"), minified).unwrap();
        let p1: Value = serde_json::from_str(&read(cwd, json!({"path":"min.js","start_line":1})).unwrap()).unwrap();
        assert_eq!(p1["end_line"], 1);
        assert_eq!(p1["next_line"], 2);
        assert!(p1["content"].as_str().unwrap().contains("单行过长已截断"));
        let p2: Value = serde_json::from_str(&read(cwd, json!({"path":"min.js","start_line":2})).unwrap()).unwrap();
        assert_eq!(p2["content"], format!("{}|second-line", a(2, "second-line")));
    }
}

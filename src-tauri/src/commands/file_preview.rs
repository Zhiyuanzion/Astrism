//! Read-only previews of ordinary local files. Media travels in chunks, without
//! the old 4 MiB image limit; Office documents are rendered as extracted content.
use base64::{engine::general_purpose::STANDARD, Engine};
use quick_xml::{
    events::{BytesRef, BytesStart, Event},
    Reader,
};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{Cursor, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use zip::ZipArchive;

const CHUNK: usize = 4 * 1024 * 1024;
pub(super) const TEXT_PAGE: usize = 1024 * 1024;
// Bound the amount of expanded XML/material rendered in the preview, not the
// source file size. The original document remains available via Open.
const XML_PAGE: u64 = 32 * 1024 * 1024;
const CONTENT_PAGE: usize = 2 * 1024 * 1024;

fn ordinary_path(raw: &str) -> Result<PathBuf, String> {
    let path = Path::new(raw);
    if !path.is_absolute() {
        return Err("需要本地绝对路径".into());
    }
    fs::canonicalize(path).map_err(|e| format!("文件不存在或无法访问: {e}"))
}

pub(super) fn display_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    #[cfg(windows)]
    {
        if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{unc}");
        }
        if let Some(normal) = s.strip_prefix(r"\\?\") {
            return normal.to_owned();
        }
    }
    s.into_owned()
}

fn extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn media_mime(head: &[u8], ext: &str) -> Option<&'static str> {
    match super::attachments::file_mime(head) {
        "image/png" => Some("image/png"),
        "image/jpeg" => Some("image/jpeg"),
        "image/gif" => Some("image/gif"),
        "image/webp" => Some("image/webp"),
        "application/pdf" => Some("application/pdf"),
        _ if head.starts_with(b"BM") && ext == "bmp" => Some("image/bmp"),
        _ if head.starts_with(&[0, 0, 1, 0]) && ext == "ico" => Some("image/x-icon"),
        _ if head.get(4..8) == Some(b"ftyp")
            && (head.get(8..12) == Some(b"avif") || head.get(8..12) == Some(b"avis")) =>
        {
            Some("image/avif")
        }
        _ if ext == "svg" && String::from_utf8_lossy(head).contains("<svg") => {
            Some("image/svg+xml")
        }
        _ if ext == "pdf" && head.windows(5).take(1024).any(|v| v == b"%PDF-") => {
            Some("application/pdf")
        }
        _ => None,
    }
}

pub(super) fn text_page(bytes: &[u8], partial: bool) -> Option<String> {
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let le = bytes[0] == 0xff;
        let units = bytes[2..]
            .chunks_exact(2)
            .map(|b| {
                if le {
                    u16::from_le_bytes([b[0], b[1]])
                } else {
                    u16::from_be_bytes([b[0], b[1]])
                }
            })
            .collect::<Vec<_>>();
        return Some(String::from_utf16_lossy(&units));
    }
    if bytes.contains(&0) {
        return None;
    }
    let text = match std::str::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) if partial && e.error_len().is_none() => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()?
        }
        _ => return None,
    };
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\x0c' | '\x1b'))
    {
        return None;
    }
    Some(text.trim_start_matches('\u{feff}').to_owned())
}

fn attr(e: &BytesStart<'_>, key: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key)
        .and_then(|a| {
            a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(|v| v.into_owned())
        })
}
fn reference(r: &BytesRef<'_>) -> String {
    if let Ok(Some(c)) = r.resolve_char_ref() {
        return c.to_string();
    }
    match r.as_ref() {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        _ => "",
    }
    .into()
}
fn xml_part<R: Read + Seek>(zip: &mut ZipArchive<R>, name: &str) -> Result<String, String> {
    let mut entry = zip
        .by_name(name)
        .map_err(|e| format!("文档内容缺失: {e}"))?;
    let mut buf = Vec::new();
    entry
        .by_ref()
        .take(XML_PAGE + 1)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() as u64 > XML_PAGE {
        return Err("此文档的单个内容部分过大，可使用默认应用打开完整文档。".into());
    }
    String::from_utf8(buf).map_err(|e| e.to_string())
}
fn paragraphs(xml: &str) -> String {
    let mut r = Reader::from_str(xml);
    let mut text = String::new();
    let mut capture = false;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) if e.local_name().as_ref() == "t" => capture = true,
            Ok(Event::End(e)) if e.local_name().as_ref() == "t" => capture = false,
            Ok(Event::Text(t)) if capture => text.push_str(&t.xml10_content()),
            Ok(Event::GeneralRef(t)) if capture => text.push_str(&reference(&t)),
            Ok(Event::CData(t)) if capture => text.push_str(&t.as_ref()),
            Ok(Event::End(e)) if e.local_name().as_ref() == "p" => text.push('\n'),
            Ok(Event::Empty(e)) if matches!(e.local_name().as_ref(), "ta" | "br") => {
                text.push(if e.local_name().as_ref() == "ta" {
                    '\t'
                } else {
                    '\n'
                })
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        if text.len() >= CONTENT_PAGE {
            break;
        }
    }
    text
}
fn shared_strings(xml: &str) -> Vec<String> {
    let mut r = Reader::from_str(xml);
    let mut out = Vec::new();
    let mut s = String::new();
    let mut capture = false;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) if e.local_name().as_ref() == "si" => s.clear(),
            Ok(Event::Start(e)) if e.local_name().as_ref() == "t" => capture = true,
            Ok(Event::End(e)) if e.local_name().as_ref() == "t" => capture = false,
            Ok(Event::Text(t)) if capture => s.push_str(&t.xml10_content()),
            Ok(Event::GeneralRef(t)) if capture => s.push_str(&reference(&t)),
            Ok(Event::End(e)) if e.local_name().as_ref() == "si" => {
                out.push(std::mem::take(&mut s))
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}
fn sheet_rows(xml: &str, shared: &[String]) -> (Vec<Vec<String>>, bool) {
    let mut r = Reader::from_str(xml);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut value = String::new();
    let mut cell = String::new();
    let mut typ = String::new();
    let mut capture = false;
    let mut rendered = 0usize;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) if e.local_name().as_ref() == "row" => row.clear(),
            Ok(Event::Start(e)) if e.local_name().as_ref() == "c" => {
                value.clear();
                cell = attr(&e, "r").unwrap_or_default();
                typ = attr(&e, "t").unwrap_or_default();
            }
            Ok(Event::Start(e)) if matches!(e.local_name().as_ref(), "v" | "t") => capture = true,
            Ok(Event::End(e)) if matches!(e.local_name().as_ref(), "v" | "t") => capture = false,
            Ok(Event::Text(t)) if capture => value.push_str(&t.xml10_content()),
            Ok(Event::GeneralRef(t)) if capture => value.push_str(&reference(&t)),
            Ok(Event::End(e)) if e.local_name().as_ref() == "c" => {
                let display = if typ == "s" {
                    value
                        .parse::<usize>()
                        .ok()
                        .and_then(|i| shared.get(i))
                        .cloned()
                        .unwrap_or_else(|| value.clone())
                } else if typ == "" {
                    if value == "1" {
                        "TRUE".into()
                    } else {
                        "FALSE".into()
                    }
                } else {
                    value.clone()
                };
                // Keep blank columns, using Excel's A..XFD coordinate convention.
                let col = cell
                    .bytes()
                    .take_while(|b| b.is_ascii_uppercase())
                    .fold(0usize, |n, b| {
                        n.saturating_mul(26).saturating_add((b - b'A' + 1) as usize)
                    });
                if col > 0 && col <= 16384 && col > row.len() + 1 {
                    row.resize(col - 1, String::new());
                }
                rendered = rendered.saturating_add(display.len() + row.len());
                row.push(display);
            }
            Ok(Event::End(e)) if e.local_name().as_ref() == "row" => {
                rows.push(std::mem::take(&mut row));
                if rendered >= CONTENT_PAGE {
                    return (rows, true);
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    (rows, false)
}
fn elements(xml: &str, name: &str, keys: &[&str]) -> Vec<Vec<String>> {
    let mut r = Reader::from_str(xml);
    let mut out = Vec::new();
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) if e.local_name().as_ref() == name => out
                .push(
                    keys.iter()
                        .map(|k| attr(&e, k).unwrap_or_default())
                        .collect(),
                ),
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}
fn office<R: Read + Seek>(source: R, ext: &str) -> Result<Value, String> {
    let mut zip = ZipArchive::new(source).map_err(|e| format!("无法读取办公文档: {e}"))?;
    let mut sections = Vec::new();
    let mut truncated = false;
    let mut total = 0usize;
    match ext {
        "docx" | "docm" => {
            let t = paragraphs(&xml_part(&mut zip, "word/document.xml")?);
            truncated = t.len() >= CONTENT_PAGE;
            sections.push(json!({"title":"文档正文","text":t}));
        }
        "pptx" | "pptm" => {
            let mut slides: Vec<_> = zip
                .file_names()
                .filter_map(|n| {
                    n.strip_prefix("ppt/slides/slide")
                        .and_then(|s| s.strip_suffix(".xml"))
                        .and_then(|s| s.parse::<usize>().ok())
                        .map(|i| (i, n.to_owned()))
                })
                .collect();
            slides.sort_unstable();
            for (i, name) in slides {
                let t = paragraphs(&xml_part(&mut zip, &name)?);
                total += t.len();
                sections.push(json!({"title":format!("幻灯片 {i}"),"text":t}));
                if total >= CONTENT_PAGE {
                    truncated = true;
                    break;
                }
            }
        }
        "xlsx" | "xlsm" => {
            let shared = xml_part(&mut zip, "xl/sharedStrings.xml")
                .ok()
                .map(|s| shared_strings(&s))
                .unwrap_or_default();
            let workbook = xml_part(&mut zip, "xl/workbook.xml")?;
            let rels = xml_part(&mut zip, "xl/_rels/workbook.xml.rels")?;
            let relationships = elements(&rels, "Relationship", &["Id", "Target"]);
            for sheet in elements(&workbook, "sheet", &["name", "r:id"]) {
                let Some(rel) = relationships.iter().find(|v| v[0] == sheet[1]) else {
                    continue;
                };
                let target = if rel[1].starts_with('/') {
                    rel[1].trim_start_matches('/').to_owned()
                } else {
                    format!("xl/{}", rel[1].trim_start_matches("./"))
                };
                let (rows, cut) = sheet_rows(&xml_part(&mut zip, &target)?, &shared);
                total += rows.iter().flatten().map(|s| s.len() + 8).sum::<usize>();
                sections.push(json!({"title":sheet[0],"rows":rows}));
                if cut || total >= CONTENT_PAGE {
                    truncated = true;
                    break;
                }
            }
        }
        _ => return Err("不支持该办公文档格式".into()),
    }
    Ok(json!({"kind":"document","sections":sections,"truncated":truncated}))
}

pub(super) fn preview_path(path: &Path) -> Result<Value, String> {
    let meta = fs::metadata(path).map_err(|e| format!("无法读取文件: {e}"))?;
    if !meta.is_file() {
        return Err("请选择普通文件".into());
    }
    let size = meta.len();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let ext = extension(&name);
    let mut file = File::open(path).map_err(|e| format!("无法打开文件: {e}"))?;
    let mut head = Vec::new();
    file.by_ref()
        .take(4096)
        .read_to_end(&mut head)
        .map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut result = if let Some(mime) = media_mime(&head, &ext) {
        json!({"kind":if mime=="application/pdf"{"pdf"}else{"image"},"mime":mime})
    } else if matches!(
        ext.as_str(),
        "docx" | "docm" | "pptx" | "pptm" | "xlsx" | "xlsm"
    ) {
        office(file, &ext).unwrap_or_else(|e| json!({"kind":"metadata","reason":e}))
    } else {
        let mut bytes = Vec::new();
        file.take(TEXT_PAGE as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        match text_page(&bytes, size > bytes.len() as u64) {
            Some(text) => {
                let truncated = size != bytes.len() as u64;
                let revision = if truncated || meta.permissions().readonly() { None }
                    else { super::project_editor::revision(&bytes, &text) };
                json!({"kind":"text","text":text,"truncated":truncated,"revision":revision})
            },
            None => {
                json!({"kind":"metadata","reason":"此格式暂不支持内嵌预览，可以使用默认应用打开。"})
            }
        }
    };
    result["size"] = json!(size);
    result["path"] = json!(display_path(path));
    result["name"] = json!(name);
    Ok(result)
}

#[tauri::command]
pub async fn local_file_preview(path: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || preview_path(&ordinary_path(&path)?))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn local_file_chunk(path: String, offset: u64) -> Result<tauri::ipc::Response, String> {
    tokio::task::spawn_blocking(move || {
        let p = ordinary_path(&path)?;
        if !p.is_file() {
            return Err("目标不是文件".into());
        }
        let mut f = File::open(p).map_err(|e| e.to_string())?;
        f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
        let mut data = Vec::with_capacity(CHUNK);
        f.take(CHUNK as u64)
            .read_to_end(&mut data)
            .map_err(|e| e.to_string())?;
        Ok(tauri::ipc::Response::new(data))
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn attachment_document_preview(name: String, data: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        let bytes = STANDARD.decode(data).map_err(|e| e.to_string())?;
        office(Cursor::new(bytes), &extension(&name))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn local_file_action(path: String, action: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let p = ordinary_path(&path)?;
        #[cfg(windows)]
        {
            windows_action(&p, &action)
        }
        #[cfg(not(windows))]
        {
            let _ = (p, action);
            Err("当前平台未提供系统文件打开操作".into())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}
#[cfg(windows)]
fn windows_action(path: &Path, action: &str) -> Result<(), String> {
    use std::{os::windows::ffi::OsStringExt, process::Command};
    use windows::{
        core::{w, PCWSTR, PWSTR},
        Win32::UI::{
            Shell::{AssocQueryStringW, ShellExecuteW, ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    };
    let path = display_path(path);
    if action == "reveal" {
        let mut cmd = Command::new("explorer.exe");
        if Path::new(&path).is_dir() {
            cmd.arg(&path);
        } else {
            cmd.arg(format!("/select,{path}"));
        }
        return cmd.spawn().map(|_| ()).map_err(|e| e.to_string());
    }
    if action == "browser" {
        let url = url::Url::from_file_path(&path).map_err(|_| "无法生成本地文件 URL")?;
        let mut len = 0u32;
        unsafe {
            let _ = AssocQueryStringW(
                ASSOCF_IS_PROTOCOL,
                ASSOCSTR_EXECUTABLE,
                w!("https"),
                PCWSTR::null(),
                None,
                &mut len,
            );
        }
        if len == 0 {
            return Err("未找到默认浏览器".into());
        }
        let mut buffer = vec![0u16; len as usize];
        unsafe {
            AssocQueryStringW(
                ASSOCF_IS_PROTOCOL,
                ASSOCSTR_EXECUTABLE,
                w!("https"),
                PCWSTR::null(),
                Some(PWSTR(buffer.as_mut_ptr())),
                &mut len,
            )
        }
        .ok()
        .map_err(|e| e.to_string())?;
        let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        return Command::new(std::ffi::OsString::from_wide(&buffer[..end]))
            .arg(url.as_str())
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string());
    }
    if action != "open" {
        return Err("未知文件操作".into());
    }
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let ret = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if ret.0 as isize <= 32 {
        Err(format!("系统无法打开此文件（{}）", ret.0 as isize))
    } else {
        Ok(())
    }
}

/// Render a real PDF page with Windows' built-in PDF engine. The source file
/// is loaded directly instead of pushing an entire PDF into a WebView iframe.
#[tauri::command]
pub async fn local_pdf_page(
    path: Option<String>,
    data: Option<String>,
    page: u32,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        #[cfg(windows)]
        {
            render_pdf(path, data, page).map_err(|e| format!("PDF 页面读取失败: {e}"))
        }
        #[cfg(not(windows))]
        {
            let _ = (path, data, page);
            Err("当前平台未提供内置 PDF 渲染，请使用默认应用打开。".into())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(windows)]
fn render_pdf(
    path: Option<String>,
    data: Option<String>,
    page: u32,
) -> windows::core::Result<Value> {
    use windows::{
        core::{Error, HSTRING},
        Data::Pdf::{PdfDocument, PdfPageRenderOptions},
        Graphics::Imaging::BitmapEncoder,
        Storage::{
            StorageFile,
            Streams::{DataReader, DataWriter, InMemoryRandomAccessStream},
        },
        Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
    };
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { RoUninitialize() };
        }
    }
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    let _apt = Apartment;
    let doc = if let Some(path) = path {
        let real = ordinary_path(&path)
            .map_err(|e| Error::new(windows::Win32::Foundation::E_FAIL, e))?;
        let file =
            StorageFile::GetFileFromPathAsync(&HSTRING::from(display_path(&real)))?.join()?;
        PdfDocument::LoadFromFileAsync(&file)?.join()?
    } else {
        let bytes = STANDARD
            .decode(data.unwrap_or_default())
            .map_err(|e| Error::new(windows::Win32::Foundation::E_FAIL, e.to_string()))?;
        let input = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&input.GetOutputStreamAt(0)?)?;
        writer.WriteBytes(&bytes)?;
        writer.StoreAsync()?.join()?;
        writer.FlushAsync()?.join()?;
        writer.DetachStream()?;
        input.Seek(0)?;
        PdfDocument::LoadFromStreamAsync(&input)?.join()?
    };
    let count = doc.PageCount()?;
    if page >= count {
        return Err(Error::new(
            windows::Win32::Foundation::E_INVALIDARG,
            "PDF 页码超出范围",
        ));
    }
    let pdf_page = doc.GetPage(page)?;
    let stream = InMemoryRandomAccessStream::new()?;
    let opts = PdfPageRenderOptions::new()?;
    opts.SetDestinationWidth(1400)?;
    opts.SetBitmapEncoderId(BitmapEncoder::PngEncoderId()?)?;
    pdf_page
        .RenderWithOptionsToStreamAsync(&stream, &opts)?
        .join()?;
    let size = u32::try_from(stream.Size()?)
        .map_err(|_| Error::new(windows::Win32::Foundation::E_FAIL, "PDF 页面图像过大"))?;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    let n = reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0u8; n as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(json!({"page":page,"page_count":count,"data":STANDARD.encode(bytes),"mime":"image/png"}))
}

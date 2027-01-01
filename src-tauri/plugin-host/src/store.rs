//! Atomic registry shared by desktop and CLI. Downloads and staged writes are
//! completed before the registry pointer moves to the new generation.
use super::{process::program_path, Registration, Registry, Starting};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use std::{
    collections::BTreeSet,
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Installed {
    pub id: String,
    pub version: String,
    pub enabled: bool,
    pub source: String,
    pub installed_at_ms: u64,
}
impl Installed {
    pub fn dir(&self, root: &Path) -> PathBuf {
        root.join(&self.id)
            .join(&self.version)
            .join(self.installed_at_ms.to_string())
    }
    pub fn manifest(&self) -> Result<Value, String> {
        let v: Value = serde_json::from_str(&self.source)
            .map_err(|e| format!("插件 {} 清单损坏: {e}", self.id))?;
        if !valid_id(&self.id)
            || semver::Version::parse(&self.version).is_err()
            || v["id"] != self.id
            || v["version"] != self.version
        {
            return Err(format!("插件 {} 注册记录与清单不符", self.id));
        }
        Ok(v)
    }
}

// Resource bytes already live in the installed generation directory. Keep only
// filenames in the registry instead of duplicating JS, CSS and base64 images.
fn installed_metadata(mut manifest: Value) -> Result<String, String> {
    for key in ["files", "assets"] {
        if let Some(files) = manifest.get(key).and_then(Value::as_object) {
            let paths = files.keys().cloned().map(Value::String).collect::<Vec<_>>();
            manifest[key] = Value::Array(paths);
        }
    }
    if manifest.get("code").is_some() {
        let entry = manifest["entry"].as_str().unwrap_or("index.js").to_owned();
        manifest["entry"] = Value::String(entry.clone());
        if !manifest["files"].is_array() { manifest["files"] = Value::Array(vec![]); }
        let files = manifest["files"].as_array_mut().unwrap();
        if !files.iter().any(|path| path.as_str() == Some(&entry)) { files.push(Value::String(entry)); }
        manifest.as_object_mut().unwrap().remove("code");
    }
    serde_json::to_string(&manifest).map_err(|e| e.to_string())
}

pub fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && (2..=48).contains(&id.len())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !matches!(
            id,
            "herdr"
                | "settings"
                | "plugins"
                | "constructor"
                | "prototype"
                | "workspace"
                | "gateway"
                | "hypernova"
        )
        && relative(id)
}

pub fn relative(p: &str) -> bool {
    p.split('/').all(|seg| {
        let stem = seg
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        !seg.is_empty()
            && !seg.ends_with('.')
            && !matches!(stem.as_str(), "nul" | "aux" | "con" | "prn")
            && !((stem.starts_with("com") || stem.starts_with("lpt"))
                && stem.len() == 4
                && stem.as_bytes()[3].is_ascii_digit())
            && seg
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_'))
    })
}
pub fn web_asset(path: &str) -> bool {
    relative(path)
        && matches!(
            path.rsplit_once('.').map(|(_, ext)| ext),
            Some(
                "js" | "mjs"
                    | "css"
                    | "json"
                    | "svg"
                    | "txt"
                    | "webp"
                    | "png"
                    | "jpg"
                    | "jpeg"
                    | "gif"
                    | "woff"
                    | "woff2"
                    | "ttf"
                    | "ico"
                    | "html"
                    | "avif"
                    | "wasm"
            )
        )
}
/// A single downloadable package. Only the manifest and its declared native
/// artifact are read from the archive; no archive paths are extracted to disk.
pub struct PackageBundle {
    pub source: String,
    artifact: Option<Vec<u8>>,
}

impl PackageBundle {
    pub fn read(bytes: Vec<u8>) -> Result<Self, String> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
        let mut source = String::new();
        archive.by_name("package.hub.json").map_err(|e| e.to_string())?
            .read_to_string(&mut source).map_err(|e| e.to_string())?;
        let manifest = validate(&source)?;
        let artifact = if let Some(artifacts) = manifest["backend"].get("artifacts") {
            let path = artifacts[platform()]["url"].as_str()
                .and_then(|value| value.strip_prefix("bundle:"))
                .filter(|path| relative(path))
                .ok_or("Bundle is missing its platform backend")?;
            let mut bytes = Vec::new();
            archive.by_name(path).map_err(|e| e.to_string())?
                .read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            Some(bytes)
        } else { None };
        Ok(Self { source, artifact })
    }
}

pub fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

fn generation(start: u64) -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let mut old = LAST.load(Ordering::Relaxed);
    loop {
        let next = time.max(start.saturating_add(1)).max(old.saturating_add(1));
        match LAST.compare_exchange_weak(old, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return next,
            Err(n) => old = n,
        }
    }
}

pub fn validate(source: &str) -> Result<Value, String> {
    let m: Value =
        serde_json::from_str(source).map_err(|e| format!("无法解析插件 JSON 清单: {e}"))?;
    if m["apiVersion"] != 2 {
        return Err("插件需要声明 apiVersion: 2".into());
    }
    if !m["id"].as_str().is_some_and(valid_id) {
        return Err("插件 ID 不可用".into());
    }
    semver::Version::parse(m["version"].as_str().unwrap_or_default())
        .map_err(|e| format!("无效的插件版本: {e}"))?;
    for key in ["name", "description"] {
        if m[key].as_str().is_none_or(|s| s.trim().is_empty()) {
            return Err(format!("插件清单缺少 {key}"));
        }
    }
    let backend = m.get("backend").is_some();
    if let Some(perms) = m.get("permissions") {
        for p in perms.as_array().ok_or("permissions 必须是数组")? {
            match p.as_str() {
                Some(
                    "view" | "settings" | "metrics" | "search" | "commands" | "storage" | "events"
                    | "services" | "workspace" | "poll" | "copy",
                ) => {}
                Some("native") if backend || m["agent"].is_object() => {}
                _ => return Err(format!("不支持的插件权限 {p}")),
            }
        }
    }
    let mut paths = BTreeSet::new();
    for key in ["files", "assets"] {
        if let Some(files) = m.get(key) {
            for (path, value) in files
                .as_object()
                .ok_or_else(|| format!("{key} 必须是对象"))?
            {
                if !(web_asset(path) || (backend && relative(path)))
                    || !paths.insert(path.to_ascii_lowercase())
                {
                    return Err(format!("插件文件路径不合法或重复: {path}"));
                }
                let contents = value
                    .as_str()
                    .ok_or_else(|| format!("插件文件 {path} 内容必须是字符串"))?;
                if key == "assets" {
                    STANDARD
                        .decode(contents)
                        .map_err(|_| format!("插件资源 {path} 不是有效 base64"))?;
                }
            }
        }
    }
    if m.get("entry").is_some()
        || m.get("code").is_some()
        || (!backend && !m["agent"].is_object() && m.get("files").is_some())
    {
        let entry = m
            .get("entry")
            .map(|e| e.as_str().ok_or("entry 不是字符串"))
            .transpose()?
            .unwrap_or("index.js");
        if !relative(entry)
            || !(entry.ends_with(".js") || entry.ends_with(".mjs"))
            || !(m["code"].is_string() || m["files"][entry].is_string())
        {
            return Err("缺少有效的包内 JS 入口".into());
        }
    }
    if backend {
        let b = &m["backend"];
        let rel = b["program"]
            .as_str()
            .filter(|p| relative(p))
            .ok_or("backend.program 需要包内相对路径")?;
        if b.get("runtime").is_some()
            && !matches!(
                b["runtime"].as_str(),
                Some("node" | "python" | "powershell" | "sh")
            )
        {
            return Err("不支持的脚本运行环境".into());
        }
        if b.get("transport").is_some()
            && !matches!(b["transport"].as_str(), Some("stdio" | "oneshot"))
        {
            return Err("不支持的插件传输方式".into());
        }
        for key in ["commands", "services", "args", "host", "configKeys"] {
            if let Some(items) = b.get(key) {
                if !items
                    .as_array()
                    .is_some_and(|a| a.iter().all(Value::is_string))
                {
                    return Err(format!("backend.{key} 必须是字符串数组"));
                }
            }
        }
        if let Some(artifacts) = b.get("artifacts") {
            if paths.contains(&rel.to_ascii_lowercase())
                || paths.contains(&format!("{rel}.exe").to_ascii_lowercase())
            {
                return Err("后端入口与包内文件冲突".into());
            }
            let target = &artifacts[platform()];
            if !target["url"].is_string() {
                return Err(format!("缺少 {} 平台的后端", platform()));
            }
        } else if !(m["files"][rel].is_string() || m["assets"][rel].is_string()) {
            return Err(format!("插件包缺少后端文件 {rel}"));
        }
    }
    let mut names = BTreeSet::new();
    if let Some(tools) = m.get("tools") {
        if !backend {
            return Err("工具需要可执行后端".into());
        }
        for tool in tools.as_array().ok_or("tools 必须是数组")? {
            let name = tool["name"].as_str().ok_or("缺少工具名")?;
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
                || !names.insert(name)
            {
                return Err(format!("工具名无效或重复: {name}"));
            }
            if tool["description"]
                .as_str()
                .is_none_or(|s| s.trim().is_empty())
                || tool["inputSchema"]["type"] != "object"
            {
                return Err(format!("缺少工具 {name} 的说明或对象参数定义"));
            }
            for key in [
                "project",
                "readOnly",
                "nativeOnly",
                "desktopOnly",
                "confirmation",
            ] {
                if tool.get(key).is_some_and(|v| !v.is_boolean()) {
                    return Err(format!("工具 {name} {key} 必须是布尔值"));
                }
            }
        }
    }
    Ok(m)
}

/// Public package downloads follow ordinary HTTP redirects, including GitHub's
/// release asset CDN. They do not share the model-service client's redirect policy.
pub fn download_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::LazyLock<reqwest::Client> = std::sync::LazyLock::new(reqwest::Client::new);
    &CLIENT
}

/// An offline distribution contains a separate catalog next to its binaries.
/// Resolve files belonging to the manifest's directory, for both a remote
/// marketplace directory and a copy bundled with the desktop application.
fn package_file_url(manifest_url: &str, path: &str) -> Result<String, String> {
    if !relative(path) { return Err(format!("Invalid package file path: {path}")); }
    if manifest_url.starts_with("astrism-dist:") {
        let (dir, _) = manifest_url.rsplit_once('/').ok_or("Missing package directory")?;
        return Ok(format!("{dir}/{path}"));
    }
    reqwest::Url::parse(manifest_url).and_then(|base| base.join(path))
        .map(|url| url.to_string()).map_err(|e| e.to_string())
}

/// Directory manifests list ordinary editable files. Materialize them into the
/// same package value that the existing Store installs; no archive is needed.
pub async fn fetch_manifest(http: &reqwest::Client, dist: &Path, url: &str) -> Result<String, String> {
    let bytes = fetch(http, dist, url).await?;
    let mut manifest: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    for field in ["files", "assets"] {
        let Some(paths) = manifest[field].as_array().cloned() else { continue; };
        let mut files = serde_json::Map::new();
        for path in paths {
            let path = path.as_str().ok_or("Expected package file path")?;
            let bytes = fetch(http, dist, &package_file_url(url, path)?).await?;
            let value = if field == "assets" { STANDARD.encode(bytes) }
                else { String::from_utf8(bytes).map_err(|e| e.to_string())? };
            files.insert(path.to_owned(), Value::String(value));
        }
        manifest[field] = Value::Object(files);
    }
    if let Some(artifacts) = manifest.get_mut("backend").and_then(|b| b.get_mut("artifacts")).and_then(Value::as_object_mut) {
        for artifact in artifacts.values_mut() {
            if let Some(path) = artifact["url"].as_str() {
                if relative(path) { artifact["url"] = Value::String(package_file_url(url, path)?); }
            }
        }
    }
    serde_json::to_string(&manifest).map_err(|e| e.to_string())
}

pub async fn fetch(http: &reqwest::Client, dist: &Path, url: &str) -> Result<Vec<u8>, String> {
    if let Some(rel) = url.strip_prefix("astrism-dist:") {
        if !relative(rel) {
            return Err("无效的随附包路径".into());
        }
        let base = dist.canonicalize().map_err(|e| e.to_string())?;
        let path = base.join(rel).canonicalize().map_err(|e| e.to_string())?;
        if !path.starts_with(base) {
            return Err("插件包不在分发目录内".into());
        }
        return tokio::fs::read(path).await.map_err(|e| e.to_string());
    }
    let url = reqwest::Url::parse(url).map_err(|e| format!("插件地址无效: {e}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("请输入 HTTP(S) 插件包地址".into());
    }
    let res = http
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("下载插件失败: {e}"))?;
    if !res.status().is_success() {
        return Err(format!("Plugin download returned HTTP {}", res.status()));
    }
    res.bytes()
        .await
        .map(|b| b.to_vec())
        .map_err(|e| format!("读取插件包失败: {e}"))
}

#[derive(Clone)]
pub struct Store {
    pub root: PathBuf,
    pub dist: PathBuf,
}
/// A candidate is unpacked at its permanent path so a running Windows executable need
/// never be moved. The separate lease protects it from GC until it is published/dropped.
struct Candidate {
    item: Installed,
    dir: PathBuf,
    lease: Option<fs::File>,
    lease_path: PathBuf,
    published: bool,
}
impl Drop for Candidate {
    fn drop(&mut self) {
        if !self.published {
            let _ = fs::remove_dir_all(&self.dir);
        }
        self.lease.take();
        let _ = fs::remove_file(&self.lease_path);
    }
}
impl Store {
    pub fn list(&self) -> Result<Vec<Installed>, String> {
        let bytes = match fs::read(self.root.join("installed.json")) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(format!("读取插件注册表失败: {e}")),
        };
        let items: Vec<Installed> =
            serde_json::from_slice(&bytes).map_err(|e| format!("插件注册表损坏: {e}"))?;
        for item in &items {
            item.manifest()?;
        }
        Ok(items)
    }
    fn lock(&self) -> Result<fs::File, String> {
        fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .read(true)
            .open(self.root.join(".registry.lock"))
            .map_err(|e| e.to_string())?;
        lock.lock().map_err(|e| e.to_string())?;
        Ok(lock)
    }
    fn write(&self, items: &[Installed]) -> Result<(), String> {
        let mut tmp = tempfile::NamedTempFile::new_in(&self.root).map_err(|e| e.to_string())?;
        serde_json::to_writer(&mut tmp, items).map_err(|e| e.to_string())?;
        tmp.flush().map_err(|e| e.to_string())?;
        tmp.persist(self.root.join("installed.json"))
            .map_err(|e| format!("保存插件注册表失败: {e}"))?;
        Ok(())
    }
    pub async fn install_checked(
        &self,
        http: &reqwest::Client,
        source: &str,
        enabled: Option<bool>,
        registry: &Registry,
        make: impl FnOnce(&Installed) -> Result<Registration, String>,
    ) -> Result<Installed, String> {
        let m = validate(source)?;
        let prior = self.list()?.into_iter().find(|i| Some(i.id.as_str()) == m["id"].as_str());
        let artifact = if let Some(artifacts) = m["backend"].get("artifacts") {
            let target = &artifacts[platform()];
            Some(fetch(http, &self.dist, target["url"].as_str().unwrap()).await?)
        } else { None };
        self.install_materialized(m, artifact, prior, enabled, registry, make).await
    }

    pub async fn install_bundle_checked(
        &self,
        bundle: PackageBundle,
        enabled: Option<bool>,
        registry: &Registry,
        make: impl FnOnce(&Installed) -> Result<Registration, String>,
    ) -> Result<Installed, String> {
        let m = validate(&bundle.source)?;
        let prior = self.list()?.into_iter().find(|i| Some(i.id.as_str()) == m["id"].as_str());
        self.install_materialized(m, bundle.artifact, prior, enabled, registry, make).await
    }

    async fn install_materialized(
        &self, m: Value, artifact: Option<Vec<u8>>,
        prior: Option<Installed>, enabled: Option<bool>, registry: &Registry,
        make: impl FnOnce(&Installed) -> Result<Registration, String>,
    ) -> Result<Installed, String> {
        if m["backend"].get("artifacts").is_some() && artifact.is_none() {
            return Err("Missing package backend".into());
        }
        let store = self.clone();
        let previous = prior.clone();
        let mut staged = tokio::task::spawn_blocking(move || {
            store.stage(&m, artifact, enabled, previous.as_ref())
        })
        .await
        .map_err(|e| e.to_string())??;
        self.activate(&staged.item, prior.as_ref(), registry, make)
            .await?;
        staged.published = true;
        Ok(staged.item.clone())
    }
    fn check_conflicts(m: &Value, list: &[Installed]) -> Result<(), String> {
        let names: BTreeSet<_> = m["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| d["name"].as_str().unwrap())
            .collect();
        for item in list
            .iter()
            .filter(|i| Some(i.id.as_str()) != m["id"].as_str())
        {
            let other = item.manifest()?;
            for tool in other["tools"].as_array().into_iter().flatten() {
                if tool["name"].as_str().is_some_and(|n| names.contains(n)) {
                    return Err(format!("{} 已提供工具 {}", item.id, tool["name"]));
                }
            }
            if m["agent"]["key"].is_string() && m["agent"]["key"] == other["agent"]["key"] {
                return Err(format!("{} 已提供此 Agent", item.id));
            }
        }
        Ok(())
    }
    fn lease_path(&self, dir: &Path) -> PathBuf {
        // Use the path components as stored in our registry; never read package-provided lock files.
        self.root
            .join(".activating")
            .join(dir.strip_prefix(&self.root).unwrap())
    }
    fn stage(
        &self,
        m: &Value,
        artifact: Option<Vec<u8>>,
        enabled: Option<bool>,
        prev: Option<&Installed>,
    ) -> Result<Candidate, String> {
        let _lock = self.lock()?;
        let list = self.list()?;
        let id = m["id"].as_str().unwrap();
        if list.iter().find(|p| p.id == id) != prev {
            return Err("插件安装状态已变更".into());
        }
        Self::check_conflicts(m, &list)?;
        let mut record = Installed {
            id: id.to_owned(),
            version: m["version"].as_str().unwrap().to_owned(),
            enabled: enabled
                .or_else(|| prev.map(|p| p.enabled))
                .unwrap_or(m["defaultDisabled"] != true),
            source: installed_metadata(m.clone())?,
            installed_at_ms: generation(prev.map_or(0, |p| p.installed_at_ms)),
        };
        // Another process can stage the same version in the same millisecond.
        while record.dir(&self.root).exists() || self.lease_path(&record.dir(&self.root)).exists() {
            record.installed_at_ms = generation(record.installed_at_ms);
        }
        let staging = tempfile::tempdir_in(&self.root).map_err(|e| e.to_string())?;
        let write = |path: PathBuf, bytes: &[u8]| -> Result<(), String> {
            fs::create_dir_all(path.parent().unwrap())
                .and_then(|_| fs::write(path, bytes))
                .map_err(|e| format!("写入插件失败: {e}"))
        };
        for (path, data) in m["files"].as_object().into_iter().flatten() {
            write(staging.path().join(path), data.as_str().unwrap().as_bytes())?;
        }
        for (path, data) in m["assets"].as_object().into_iter().flatten() {
            write(
                staging.path().join(path),
                &STANDARD
                    .decode(data.as_str().unwrap())
                    .map_err(|e| e.to_string())?,
            )?;
        }
        if let Some(code) = m["code"].as_str() {
            write(
                staging
                    .path()
                    .join(m["entry"].as_str().unwrap_or("index.js")),
                code.as_bytes(),
            )?;
        }
        if let Some(backend) = m.get("backend") {
            let path = program_path(staging.path(), backend)?;
            if let Some(bytes) = artifact {
                write(path.clone(), &bytes)?;
            } else if cfg!(windows) && !path.is_file() {
                fs::rename(
                    staging.path().join(backend["program"].as_str().unwrap()),
                    &path,
                )
                .map_err(|e| e.to_string())?;
            }
            if !path.is_file() {
                return Err("缺少后端入口".into());
            }
            #[cfg(unix)]
            if backend.get("runtime").is_none() {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(path, fs::Permissions::from_mode(0o700))
                    .map_err(|e| e.to_string())?;
            }
        }
        let dest = record.dir(&self.root);
        fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
        let lease_path = self.lease_path(&dest);
        fs::create_dir_all(lease_path.parent().unwrap()).map_err(|e| e.to_string())?;
        let lease = fs::File::create_new(&lease_path).map_err(|e| e.to_string())?;
        let candidate = Candidate {
            item: record,
            dir: dest,
            lease: Some(lease),
            lease_path,
            published: false,
        };
        candidate
            .lease
            .as_ref()
            .unwrap()
            .lock()
            .map_err(|e| e.to_string())?;
        fs::rename(staging.path(), &candidate.dir).map_err(|e| e.to_string())?;
        Ok(candidate)
    }
    async fn activate(
        &self,
        item: &Installed,
        prior: Option<&Installed>,
        registry: &Registry,
        make: impl FnOnce(&Installed) -> Result<Registration, String>,
    ) -> Result<(), String> {
        let starting: Option<Starting<'_>> = if item.enabled {
            let registration = make(item)?;
            if registration.generation != item.installed_at_ms
                || registration.dir != item.dir(&self.root)
                || registration.id() != item.id
            {
                return Err("插件注册与安装代不符".into());
            }
            let _lock = self.lock()?;
            if self.list()?.iter().find(|p| p.id == item.id) != prior {
                return Err("插件安装状态已变更".into());
            }
            Some(registry.starting(registration)?)
        } else {
            None
        };
        if let Some(candidate) = &starting {
            if candidate.item.manifest["backend"].is_object() {
                candidate.item.start().await?;
            }
        }
        let _transition = registry.transition(&item.id).await;
        let _lock = self.lock()?;
        let mut list = self.list()?;
        if list.iter().find(|p| p.id == item.id) != prior {
            return Err("插件安装状态已变更".into());
        }
        let manifest = item.manifest()?;
        Self::check_conflicts(&manifest, &list)?;
        let mut entries = registry.0.write().unwrap();
        if starting.as_ref().is_some_and(|s| !s.item.current()) {
            return Err("插件安装已取消".into());
        }
        list.retain(|p| p.id != item.id);
        list.push(item.clone());
        self.write(&list)?;
        if manifest["backend"].is_object() {
            entries.installed_backends.insert(item.id.clone());
        } else {
            entries.installed_backends.remove(&item.id);
        }
        entries.publish(&item.id, starting.as_ref().map(|s| s.item.clone()));
        Ok(())
    }

    pub async fn enable_checked(
        &self,
        id: &str,
        enabled: bool,
        registry: &Registry,
        make: impl FnOnce(&Installed) -> Result<Registration, String>,
    ) -> Result<(), String> {
        if !enabled {
            return self.retire(id, false, registry).await;
        }
        let prev = {
            let _lock = self.lock()?;
            let list = self.list()?;
            let prior = list.iter().find(|i| i.id == id).ok_or("插件未安装")?;
            if prior.enabled && registry.at(id, prior.installed_at_ms).is_ok() {
                return Ok(());
            }
            prior.clone()
        };
        let mut next = prev.clone();
        next.enabled = true;
        self.activate(&next, Some(&prev), registry, make).await
    }
    async fn retire(&self, id: &str, remove: bool, registry: &Registry) -> Result<(), String> {
        if !valid_id(id) {
            return Err("非法插件 ID".into());
        }
        let _transition = registry.transition(id).await;
        let previous = self.list()?.into_iter().find(|i| i.id == id);
        if previous.is_none() && !remove {
            return Err("插件未安装".into());
        }
        // Never hold a filesystem/registry lock while a child restores external
        // settings. Only the same plugin's publication/removal waits for this ACK.
        if let Some(old) = &previous {
            if old.enabled && old.manifest()?["backend"]["deactivate"] == true {
                registry
                    .at(id, old.installed_at_ms)?
                    .call(
                        "deactivate",
                        serde_json::json!({
                            "reason":if remove{"remove"}else{"disable"}
                        }),
                    )
                    .await?;
            }
        }
        let _lock = self.lock()?;
        let mut list = self.list()?;
        if list.iter().find(|i| i.id == id) != previous.as_ref() {
            return Err("插件安装状态已变更".into());
        }
        let mut entries = registry.0.write().unwrap();
        let installed_backend = if remove {
            list.retain(|i| i.id != id);
            false
        } else {
            let item = list.iter_mut().find(|i| i.id == id).ok_or("插件未安装")?;
            item.enabled = false;
            item.manifest()?["backend"].is_object()
        };
        self.write(&list)?;
        if installed_backend {
            entries.installed_backends.insert(id.to_owned());
        } else {
            entries.installed_backends.remove(id);
        }
        entries.publish(id, None);
        Ok(())
    }
    pub async fn remove_checked(&self, id: &str, registry: &Registry) -> Result<(), String> {
        self.retire(id, true, registry).await
    }
    pub fn refresh_registry(
        &self,
        registry: &Registry,
        mut make: impl FnMut(&Installed) -> Result<Registration, String>,
    ) -> Result<Vec<Arc<Registration>>, String> {
        let _lock = self.lock()?;
        let mut items = self.list()?;
        let mut compacted = false;
        for item in &mut items {
            let source = installed_metadata(item.manifest()?)?;
            if source != item.source { item.source = source; compacted = true; }
        }
        if compacted { self.write(&items)?; }
        let registrations = items
            .iter()
            .filter(|p| p.enabled)
            .map(&mut make)
            .collect::<Result<Vec<_>, _>>()?;
        let mut backends = BTreeSet::new();
        for item in items {
            if item.manifest()?["backend"].is_object() {
                backends.insert(item.id);
            }
        }
        Ok(registry.replace(registrations, backends))
    }
    /// After retiring live processes, sweep files that are no longer referenced.
    /// Windows can retain an executable until the previous process fully exits.
    pub fn clean(&self, id: &str) -> Result<(), String> {
        if !valid_id(id) {
            return Err("非法插件 ID".into());
        }
        let _lock = self.lock()?;
        let current = self
            .list()?
            .into_iter()
            .find(|i| i.id == id)
            .map(|i| i.dir(&self.root));
        let dir = self.root.join(id);
        if let Ok(versions) = fs::read_dir(&dir) {
            for version in versions.flatten() {
                if !version.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                if let Ok(generations) = fs::read_dir(version.path()) {
                    for item in generations
                        .flatten()
                        .filter(|e| current.as_ref() != Some(&e.path()))
                    {
                        let lease_path = self.lease_path(&item.path());
                        match fs::OpenOptions::new()
                            .read(true)
                            .write(true)
                            .open(&lease_path)
                        {
                            Ok(lease) => {
                                if lease.try_lock().is_err() {
                                    continue;
                                }
                                drop(lease);
                                let _ = fs::remove_file(lease_path);
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                            Err(_) => continue, // cannot establish that the generation is idle
                        }
                        let _ = if item.path().is_dir() {
                            fs::remove_dir_all(item.path())
                        } else {
                            fs::remove_file(item.path())
                        };
                    }
                }
                let _ = fs::remove_dir(version.path());
            }
            let _ = fs::remove_dir(dir);
        }
        Ok(())
    }
}

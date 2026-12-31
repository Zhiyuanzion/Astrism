//! Resolve installation only from the official ACP index, never from UI-supplied URLs.
use super::*;
use crate::models::RegistryInstall;
use sha2::{Digest, Sha256};
use std::{fs, io::Read, path::Component};

const INDEX: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
static INSTALL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(crate) fn root() -> Result<PathBuf, String> {
    let home = catalog::home_dir_path();
    if !home.is_absolute() {
        return Err("无法定位用户目录".into());
    }
    Ok(home.join(".astrism/acp"))
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn platform() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        os => os,
    };
    let suffix = if cfg!(target_env = "musl") {
        "-musl"
    } else {
        ""
    };
    format!("{os}-{}{suffix}", std::env::consts::ARCH)
}

async fn get(url: &str, seconds: u64) -> Result<reqwest::Response, String> {
    reqwest::Client::builder()
        .https_only(true)
        .user_agent("Astrism/ACP")
        .timeout(Duration::from_secs(seconds))
        .build()
        .map_err(err)?
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(err)
}

async fn index() -> Result<Vec<Value>, String> {
    let mut response = get(INDEX, 25).await?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(err)? {
        if bytes.len() + chunk.len() > 8 * 1024 * 1024 {
            return Err("ACP 索引过大".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let mut value: Value = serde_json::from_slice(&bytes).map_err(err)?;
    if !value["version"]
        .as_str()
        .is_some_and(|s| s.starts_with("1."))
    {
        return Err("不支持的 ACP Registry 版本".into());
    }
    serde_json::from_value(value["agents"].take()).map_err(err)
}

fn distribution(entry: &Value) -> Option<(&'static str, &Value)> {
    let d = &entry["distribution"];
    [
        ("binary", &d["binary"][platform()]),
        ("npx", &d["npx"]),
        ("uvx", &d["uvx"]),
    ]
    .into_iter()
    .find(|(_, v)| v.is_object())
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v[key]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("ACP 清单缺少 {key}"))
}

fn runner(kind: &str) -> Result<(String, Vec<String>), String> {
    #[cfg(windows)]
    if kind == "npx" {
        let node = catalog::command_on_path("node").ok_or("需要安装 Node.js 和 npm")?;
        let script = Path::new(&node).with_file_name("node_modules/npm/bin/npx-cli.js");
        if !script.is_file() {
            return Err("当前 Node.js 未安装 npm / npx".into());
        }
        return Ok((
            node,
            vec![script.to_string_lossy().into_owned(), "--yes".into()],
        ));
    }
    let path = catalog::command_on_path(kind).ok_or_else(|| {
        format!(
            "未安装 {kind}，请先安装 {}",
            if kind == "uvx" {
                "uv"
            } else {
                "Node.js 和 npm"
            }
        )
    })?;
    Ok((
        path,
        if kind == "npx" {
            vec!["--yes".into()]
        } else {
            vec![]
        },
    ))
}

#[tauri::command]
pub async fn acp_registry_list() -> Result<Value, String> {
    let entries = index().await?;
    let mut rows = Vec::new();
    let npx_error = runner("npx").err();
    let uvx_error = runner("uvx").err();
    for e in entries {
        if e["id"].as_str().is_some_and(|id| crate::commands::agents::adapter_for(id).native_acp().is_some()) {
            continue;
        }
        let (kind, d) = distribution(&e).unwrap_or(("", &Value::Null));
        let reason = match kind {
            "" => Some(format!("暂无 {} 发行包", platform())),
            "binary" => None,
            "npx" => npx_error.clone(),
            _ => uvx_error.clone(),
        };
        rows.push(json!({"id":e["id"],"name":e["name"],"version":e["version"],
            "description":e["description"],"distribution":kind,"reason":reason,
            "source":d.get("package").unwrap_or(&d["archive"])}));
    }
    Ok(json!({"platform":platform(),"agents":rows}))
}

fn relative(path: &Path) -> Result<PathBuf, String> {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::Normal(p) if !p.to_string_lossy().contains(':') => out.push(p),
            Component::CurDir => {}
            _ => return Err("发行包包含越界路径".into()),
        }
    }
    Ok(out)
}

fn unpack(file: &Path, dir: &Path, cmd: &Path) -> Result<(), String> {
    let mut input = fs::File::open(file).map_err(err)?;
    let mut header = [0; 4];
    input.read_exact(&mut header).map_err(err)?;
    use std::io::Seek;
    input.rewind().map_err(err)?;
    let mut remaining = 4_u64 * 1024 * 1024 * 1024;
    let mut copy = |path: &Path, reader: &mut dyn Read, mode: u32| -> Result<(), String> {
        let dest = dir.join(relative(path)?);
        fs::create_dir_all(dest.parent().ok_or("路径无效")?).map_err(err)?;
        let mut output = fs::File::create_new(&dest).map_err(err)?;
        let n = std::io::copy(&mut reader.take(remaining + 1), &mut output).map_err(err)?;
        remaining = remaining.checked_sub(n).ok_or("发行包解压超出限制")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dest, fs::Permissions::from_mode(mode & 0o755 | 0o600))
                .map_err(err)?;
        }
        let _ = mode;
        Ok(())
    };
    if header.starts_with(b"PK") {
        let mut archive = zip::ZipArchive::new(input).map_err(err)?;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(err)?;
            if entry.is_dir() {
                continue;
            }
            let path = entry.enclosed_name().ok_or("压缩包路径无效")?;
            let mode = entry.unix_mode().unwrap_or(0o644);
            copy(&path, &mut entry, mode)?;
        }
    } else if header.starts_with(&[31, 139]) || header.starts_with(b"BZh") {
        let reader: Box<dyn Read> = if header[0] == 31 {
            Box::new(flate2::read::GzDecoder::new(input))
        } else {
            Box::new(bzip2::read::BzDecoder::new(input))
        };
        for entry in tar::Archive::new(reader).entries().map_err(err)? {
            let mut entry = entry.map_err(err)?;
            if entry.header().entry_type().is_dir() {
                continue;
            }
            if !entry.header().entry_type().is_file() {
                return Err("不支持发行包中的链接或特殊文件".into());
            }
            let path = entry.path().map_err(err)?.into_owned();
            let mode = entry.header().mode().map_err(err)?;
            copy(&path, &mut entry, mode)?;
        }
    } else {
        copy(cmd, &mut input, 0o755)?;
    }
    let exe = dir.join(cmd);
    if !exe.is_file() {
        return Err("发行包中没有清单指定的入口".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(exe, fs::Permissions::from_mode(0o755)).map_err(err)?;
    }
    Ok(())
}

async fn binary(d: &Value, dir: &Path) -> Result<String, String> {
    let cmd = relative(Path::new(field(d, "cmd")?))?;
    let mut response = get(field(d, "archive")?, 300).await?;
    let file = tempfile::NamedTempFile::new_in(dir).map_err(err)?;
    let mut output = tokio::fs::File::from_std(file.reopen().map_err(err)?);
    let mut digest = Sha256::new();
    let mut length = 0_u64;
    while let Some(chunk) = response.chunk().await.map_err(err)? {
        length += chunk.len() as u64;
        if length > 2_147_483_648 {
            return Err("下载超出 2 GB 限制".into());
        }
        digest.update(&chunk);
        tokio::io::AsyncWriteExt::write_all(&mut output, &chunk)
            .await
            .map_err(err)?;
    }
    tokio::io::AsyncWriteExt::flush(&mut output)
        .await
        .map_err(err)?;
    drop(output);
    if let Some(expected) = d["sha256"].as_str() {
        let actual: String = digest
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if !expected.eq_ignore_ascii_case(&actual) {
            return Err("ACP 发行包 SHA-256 校验失败".into());
        }
    }
    let dir = dir.to_owned();
    tokio::task::spawn_blocking(move || {
        unpack(file.path(), &dir, &cmd)?;
        Ok(dir.join(cmd).to_string_lossy().into_owned())
    })
    .await
    .map_err(err)?
}

fn registration(agent: &CustomAgent) -> Option<&RegistryInstall> {
    agent.adapter.as_ref()?.registry.as_ref()
}

pub(crate) fn cleanup_registry(agent: &CustomAgent) {
    let Some(reg) = registration(agent) else {
        return;
    };
    let Ok(root) = root() else { return };
    if !reg.directory.starts_with("agent-")
        || !reg
            .directory
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return;
    }
    let dir = root.join(&reg.directory);
    if dir
        .symlink_metadata()
        .is_ok_and(|m| m.is_dir() && !m.is_symlink())
        && fs::read_to_string(dir.join(".astrism-install")).is_ok_and(|owner| owner == reg.id)
    {
        let _ = fs::remove_dir_all(dir);
    }
}

async fn control(
    state: &AppState,
    agent: &CustomAgent,
    method: Option<String>,
) -> Result<Value, String> {
    let cwd = std::env::temp_dir().to_string_lossy().into_owned();
    let argv = argv_for_agent(agent)?;
    let reg = registration(agent).cloned();
    let timeout = if method.is_some() { 300 } else { 180 };
    tokio::time::timeout(
        Duration::from_secs(timeout),
        acp::probe_and_auth(state, &agent.id, &cwd, argv, reg, method),
    )
    .await
    .map_err(|_| "ACP 连接超时，请检查网络或登录状态".to_string())?
}

#[tauri::command]
pub async fn acp_registry_auth(
    state: State<'_, AppState>,
    agent: String,
    method: Option<String>,
) -> Result<Value, String> {
    let item = installed(&state, &agent)
        .await?
        .filter(|a| registration(a).is_some())
        .ok_or("未安装该 ACP Agent")?;
    control(&state, &item, method).await
}

#[tauri::command]
pub async fn acp_registry_install(
    state: State<'_, AppState>,
    id: String,
    version: String,
) -> Result<Value, String> {
    let _guard = INSTALL.try_lock().map_err(|_| "另一个 ACP 安装正在进行")?;
    let entry = index()
        .await?
        .into_iter()
        .find(|e| e["id"] == id)
        .ok_or("该 Agent 已下架")?;
    if field(&entry, "version")? != version {
        return Err("版本已变更，请刷新市场后重试".into());
    }
    let find = |a: &&CustomAgent| registration(a).is_some_and(|r| r.id == id);
    let old = state
        .config
        .read()
        .await
        .custom_agents
        .iter()
        .find(find)
        .cloned();
    if let Some(previous) = old.as_ref().and_then(registration) {
        if previous.version == version {
            return Err("当前版本已安装".into());
        }
        if let (Ok(a), Ok(b)) = (
            semver::Version::parse(&previous.version),
            semver::Version::parse(&version),
        ) {
            if a > b {
                return Err("已安装版本高于市场版本".into());
            }
        }
    }
    let (kind, d) = distribution(&entry).ok_or("没有适配当前平台的发行包")?;
    let base = root()?;
    fs::create_dir_all(&base).map_err(err)?;
    let staging = tempfile::Builder::new()
        .prefix("agent-")
        .tempdir_in(base)
        .map_err(err)?;
    let dest = staging.path();
    let directory = dest
        .file_name()
        .ok_or("安装目录无效")?
        .to_string_lossy()
        .into_owned();
    let (command, mut args) = if kind == "binary" {
        (binary(d, &dest).await?, Vec::new())
    } else {
        let (program, mut args) = runner(kind)?;
        let package = field(d, "package")?;
        if package.starts_with('-') || package.contains(char::is_whitespace) {
            return Err("无效的包标识".into());
        }
        args.push(package.into());
        (program, args)
    };
    if let Some(extra) = d.get("args") {
        args.extend(serde_json::from_value::<Vec<String>>(extra.clone()).map_err(err)?);
    }
    let env =
        serde_json::from_value(d.get("env").cloned().unwrap_or_else(|| json!({}))).map_err(err)?;
    let name = field(&entry, "name")?.trim().to_owned();
    if name.encode_utf16().count() > 60 {
        return Err("Agent 名称过长".into());
    }
    let description = entry["description"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&name)
        .chars()
        .take(200)
        .collect();
    let mut agent = CustomAgent {
        id: old.as_ref().map(|a| a.id.clone()).unwrap_or_else(next_id),
        name,
        command,
        adapter: Some(AgentAdapterProfile {
            transport: "acp".into(),
            args,
            description,
            load_session: false,
            registry: Some(RegistryInstall {
                id: id.clone(),
                version,
                distribution: kind.into(),
                directory,
                env,
            }),
            models: None,
            permissions: None,
            transcripts: None,
        }),
    };
    fs::write(dest.join(".astrism-install"), &id).map_err(err)?;
    let probe = control(&state, &agent, None).await?;
    agent.adapter.as_mut().unwrap().load_session = probe["load_session"] == true;
    let mut cfg = state.config.write().await;
    let mut updated = cfg.clone();
    if let Some(previous) = &old {
        let slot = updated
            .custom_agents
            .iter_mut()
            .find(|a| a.id == previous.id)
            .ok_or("安装期间原插件已卸载")?;
        *slot = agent.clone();
    } else {
        updated.custom_agents.push(agent.clone());
    }
    // A real official ACP installation also installs its matching managed bridge.
    if let Some(spec) = agent.registry_plugin().and_then(crate::plugins::agents::external_spec) {
        updated.install_agent_package(crate::plugins::agents::AgentPackage::managed(spec))?;
    }
    crate::commands::persist_config(&state, &updated)?;
    *cfg = updated;
    drop(cfg);
    let _ = staging.keep();
    if let Some(previous) = old {
        acp::forget_agent(&state, &previous.id).await;
        cleanup_registry(&previous);
    }
    Ok(json!({"agent":agent,"pluginId":agent.registry_plugin(),"methods":probe["methods"]}))
}

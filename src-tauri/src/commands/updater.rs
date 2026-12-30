use crate::models::AppState;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use tokio::io::AsyncWriteExt;

const DEFAULT_REPO: &str = "Zhiyuanzion/Astrism";
const USER_AGENT: &str = "Astrism-Updater/1.0";
pub const EVENT_UPDATE_PROGRESS: &str = "hub-update-progress";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UpdateAsset {
    pub name: String,
    pub download_url: String,
    pub size: u64,
    pub content_type: String,
    /// "portable_exe" | "zip" | "installer"
    pub install_kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub channel: String,
    pub current_version: String,
    pub latest_version: String,
    pub tag_name: String,
    pub name: String,
    pub body: String,
    pub published_at: String,
    pub html_url: String,
    pub prerelease: bool,
    pub has_update: bool,
    pub asset: Option<UpdateAsset>,
    pub checked_at_ms: u64,
}

fn current_app_version() -> String {
    env!("ASTRISM_BUILD_VERSION").trim().to_string()
}

fn current_build_sha() -> &'static str {
    env!("ASTRISM_BUILD_SHA").trim()
}

fn current_build_commit_ts() -> i64 {
    env!("ASTRISM_BUILD_COMMIT_TS").trim().parse::<i64>().unwrap_or(0)
}

fn parse_rfc3339_ts(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    chrono::DateTime::parse_from_rfc3339(trimmed)
        .ok()
        .map(|dt| dt.timestamp())
}

fn parse_loose_semver(raw: &str) -> Option<semver::Version> {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    if let Ok(v) = semver::Version::parse(clean) {
        return Some(v);
    }
    // Support 2-part versions like "0.3" -> "0.3.0"
    let parts: Vec<&str> = clean.split('.').collect();
    if parts.len() == 2 && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit())) {
        return semver::Version::parse(&format!("{clean}.0")).ok();
    }
    None
}

pub(crate) fn is_newer_release(
    channel: &str,
    current: &str,
    current_sha: &str,
    current_commit_ts: i64,
    latest: &str,
    published_at: &str,
) -> bool {
    let cur_clean = current.trim().trim_start_matches(['v', 'V']);
    let lat_clean = latest.trim().trim_start_matches(['v', 'V']);
    if lat_clean.is_empty() || cur_clean.eq_ignore_ascii_case(lat_clean) {
        return false;
    }

    let sha = current_sha.trim();
    if !sha.is_empty() && lat_clean.to_ascii_lowercase().contains(&sha.to_ascii_lowercase()) {
        return false;
    }

    let published_ts = parse_rfc3339_ts(published_at);

    // For CI channel, never suggest a build published at or before our current commit timestamp.
    if channel == "ci" {
        if let Some(pub_ts) = published_ts {
            if current_commit_ts > 0 {
                return pub_ts > current_commit_ts + 60;
            }
        }
    }

    match (parse_loose_semver(cur_clean), parse_loose_semver(lat_clean)) {
        (Some(c), Some(l)) => {
            let c_base = (c.major, c.minor, c.patch);
            let l_base = (l.major, l.minor, l.patch);
            if l_base != c_base {
                // If latest is a prerelease and older than our local commit, do not downgrade.
                if !l.pre.is_empty() {
                    if let Some(pub_ts) = published_ts {
                        if current_commit_ts > 0 && pub_ts <= current_commit_ts + 60 {
                            return false;
                        }
                    }
                }
                return l_base > c_base;
            }
            // Same major.minor.patch:
            if !c.pre.is_empty() && l.pre.is_empty() {
                return true;
            }
            if c.pre.is_empty() && !l.pre.is_empty() {
                return false;
            }
            // Both are prereleases (e.g. hash tags like 0.0.3-8ac5fcf vs 0.0.3-2b9c8f8):
            // compare chronologically by release publish time instead of lexicographical hash order.
            if let Some(pub_ts) = published_ts {
                if current_commit_ts > 0 {
                    return pub_ts > current_commit_ts + 60;
                }
            }
            l > c
        }
        _ => {
            if let Some(pub_ts) = published_ts {
                if current_commit_ts > 0 {
                    return pub_ts > current_commit_ts + 60;
                }
            }
            cur_clean != lat_clean
        }
    }
}

fn validate_download_url(raw: &str) -> Result<url::Url, String> {
    let parsed = url::Url::parse(raw.trim()).map_err(|e| format!("无效的下载地址: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("仅允许通过 HTTPS 下载更新包".into());
    }
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let allowed = host == "github.com"
        || host.ends_with(".github.com")
        || host == "githubusercontent.com"
        || host.ends_with(".githubusercontent.com");
    if !allowed {
        return Err(format!("不允许从非 GitHub 域名下载更新包: {host}"));
    }
    Ok(parsed)
}

fn score_asset_for_platform(name: &str, os: &str, arch: &str) -> Option<(u8, &'static str)> {
    let lower = name.to_ascii_lowercase();
    // Skip checksums, signatures, source tarballs
    if lower.ends_with(".sha256")
        || lower.ends_with(".sig")
        || lower.ends_with(".asc")
        || lower.ends_with(".txt")
        || lower.ends_with(".json")
    {
        return None;
    }

    let arch_mismatch = match arch {
        "x86_64" => lower.contains("arm64") || lower.contains("aarch64"),
        "aarch64" => lower.contains("x86_64") || lower.contains("x64") || lower.contains("amd64"),
        _ => false,
    };
    if arch_mismatch {
        return None;
    }

    match os {
        "windows" => {
            if lower.contains("macos")
                || lower.contains("darwin")
                || lower.contains("linux")
                // A combined archive uses this name so older one-exe
                // updaters select the installer rather than unpack half a pair.
                || (lower.contains("aureole") && lower != "astrism-aureole-windows-x64-portable.zip")
                || lower.ends_with(".dmg")
                || lower.ends_with(".appimage")
                || lower.ends_with(".deb")
                || lower.ends_with(".rpm")
            {
                return None;
            }
            let is_setup = lower.contains("setup") || lower.contains("installer") || lower.contains("nsis");
            if lower.ends_with(".exe") && !is_setup {
                let score = if lower.contains("astrism") { 100 } else { 90 };
                Some((score, "portable_exe"))
            } else if lower.ends_with(".zip") {
                Some((if lower == "astrism-aureole-windows-x64-portable.zip" {110} else {85}, "zip"))
            } else if lower.ends_with(".exe") && is_setup {
                Some((70, "installer"))
            } else if lower.ends_with(".msi") {
                Some((65, "installer"))
            } else {
                None
            }
        }
        "macos" => {
            if lower.contains("win") || lower.contains("linux") || lower.ends_with(".exe") || lower.ends_with(".msi") {
                return None;
            }
            if lower.ends_with(".dmg") {
                Some((90, "installer"))
            } else if lower.ends_with(".zip") {
                Some((80, "zip"))
            } else {
                None
            }
        }
        _ => {
            if lower.contains("win") || lower.contains("macos") || lower.contains("darwin") || lower.ends_with(".exe") {
                return None;
            }
            if lower.ends_with(".appimage") {
                Some((95, "portable_exe"))
            } else if lower.ends_with(".zip") {
                Some((80, "zip"))
            } else {
                None
            }
        }
    }
}

pub(crate) fn pick_release_asset(assets: &[Value], os: &str, arch: &str) -> Option<UpdateAsset> {
    let mut best: Option<(u8, UpdateAsset)> = None;
    for item in assets {
        let Some(name) = item.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(url) = item.get("browser_download_url").and_then(Value::as_str) else {
            continue;
        };
        let Some((score, kind)) = score_asset_for_platform(name, os, arch) else {
            continue;
        };
        let asset = UpdateAsset {
            name: name.to_string(),
            download_url: url.to_string(),
            size: item.get("size").and_then(Value::as_u64).unwrap_or(0),
            content_type: item
                .get("content_type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            install_kind: kind.to_string(),
        };
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, asset));
        }
    }
    best.map(|(_, a)| a)
}

async fn fetch_github_json(client: &reqwest::Client, url: &str) -> Result<(u16, Value), String> {
    let resp = client
        .get(url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("连接 GitHub Releases 失败: {e}"))?;
    let status = resp.status().as_u16();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("读取 GitHub 响应失败: {e}"))?;
    let val = serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
    Ok((status, val))
}

fn is_ci_release(r: &Value) -> bool {
    if r.get("prerelease").and_then(Value::as_bool).unwrap_or(false) {
        return true;
    }
    let tag = r["tag_name"].as_str().unwrap_or("").to_ascii_lowercase();
    let name = r["name"].as_str().unwrap_or("").to_ascii_lowercase();
    ["ci", "nightly", "canary", "dev", "alpha", "beta", "rc"]
        .iter()
        .any(|kw| tag.contains(kw) || name.contains(kw))
}

#[tauri::command]
pub async fn hub_check_update(
    state: State<'_, AppState>,
    channel: Option<String>,
) -> Result<UpdateCheckResult, String> {
    let ch = match channel.as_deref().map(str::trim) {
        Some("ci") => "ci",
        _ => "release",
    };
    let current = current_app_version();

    let release: Option<Value> = if ch == "release" {
        let latest_url = format!("https://api.github.com/repos/{DEFAULT_REPO}/releases/latest");
        let (status, val) = fetch_github_json(&state.http, &latest_url).await?;
        if status == 200 && val.is_object() {
            Some(val)
        } else if status == 404 {
            None
        } else {
            let msg = val["message"].as_str().unwrap_or("GitHub API 返回异常");
            return Err(format!("检查 Release 更新失败 (HTTP {status}): {msg}"));
        }
    } else {
        // CI channel: prefer latest prerelease / CI-tagged release (publicly downloadable),
        // then fall back to latest overall release, then latest successful GitHub Actions run.
        let list_url = format!("https://api.github.com/repos/{DEFAULT_REPO}/releases?per_page=15");
        let (status, val) = fetch_github_json(&state.http, &list_url).await?;
        if status != 200 {
            let msg = val["message"].as_str().unwrap_or("GitHub API 返回异常");
            return Err(format!("检查 CI 更新失败 (HTTP {status}): {msg}"));
        }
        let non_drafts: Vec<Value> = val
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter(|r| !r.get("draft").and_then(Value::as_bool).unwrap_or(false))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if let Some(ci_rel) = non_drafts.iter().find(|r| is_ci_release(r)).cloned() {
            Some(ci_rel)
        } else if let Some(first_rel) = non_drafts.into_iter().next() {
            Some(first_rel)
        } else {
            // Fallback: inspect latest successful GitHub Actions run on main
            let runs_url = format!(
                "https://api.github.com/repos/{DEFAULT_REPO}/actions/runs?branch=main&status=success&per_page=5"
            );
            if let Ok((200, runs_val)) = fetch_github_json(&state.http, &runs_url).await {
                if let Some(run) = runs_val["workflow_runs"].as_array().and_then(|a| a.first()) {
                    let sha = run["head_sha"].as_str().unwrap_or("");
                    let short_sha: String = sha.chars().take(7).collect();
                    let run_name = run["display_title"]
                        .as_str()
                        .or_else(|| run["name"].as_str())
                        .unwrap_or("CI Build")
                        .to_string();
                    let html_url = run["html_url"]
                        .as_str()
                        .unwrap_or("https://github.com/Zhiyuanzion/Astrism/actions")
                        .to_string();
                    let published_at = run["updated_at"].as_str().unwrap_or("").to_string();
                    let latest_tag = format!("ci-{short_sha}");
                    let has_update = !short_sha.is_empty()
                        && is_newer_release(
                            "ci",
                            &current,
                            current_build_sha(),
                            current_build_commit_ts(),
                            &latest_tag,
                            &published_at,
                        );
                    return Ok(UpdateCheckResult {
                        channel: "ci".into(),
                        current_version: current,
                        latest_version: latest_tag.clone(),
                        tag_name: latest_tag,
                        name: format!("CI 构建 #{run_num} · {run_name}", run_num = run["run_number"].as_u64().unwrap_or(0)),
                        body: format!(
                            "最新 CI 构建 commit `{short_sha}` 已通过。\n\n该仓库当前暂无公开 CI Release 附件，可点击下方按钮前往 GitHub Actions 下载产物，或使用本地 `update-build.cmd` 同步构建。"
                        ),
                        published_at,
                        html_url,
                        prerelease: true,
                        has_update,
                        asset: None,
                        checked_at_ms: crate::models::now_ms(),
                    });
                }
            }
            None
        }
    };

    let Some(release) = release else {
        return Ok(UpdateCheckResult {
            channel: ch.into(),
            current_version: current.clone(),
            latest_version: current,
            tag_name: String::new(),
            name: if ch == "ci" { "暂无可用 CI 构建".into() } else { "暂无正式版 Release".into() },
            body: String::new(),
            published_at: String::new(),
            html_url: format!("https://github.com/{DEFAULT_REPO}/releases"),
            prerelease: ch == "ci",
            has_update: false,
            asset: None,
            checked_at_ms: crate::models::now_ms(),
        });
    };

    let tag_name = release["tag_name"].as_str().unwrap_or("").trim().to_string();
    let latest_version = tag_name.trim_start_matches(['v', 'V']).to_string();
    let name = release["name"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&tag_name)
        .to_string();
    let body = release["body"].as_str().unwrap_or("").to_string();
    let published_at = release["published_at"].as_str().unwrap_or("").to_string();
    let html_url = release["html_url"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://github.com/{DEFAULT_REPO}/releases"));
    let prerelease = release["prerelease"].as_bool().unwrap_or(false);
    let assets = release["assets"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let asset = pick_release_asset(assets, std::env::consts::OS, std::env::consts::ARCH);
    let has_update = is_newer_release(
        ch,
        &current,
        current_build_sha(),
        current_build_commit_ts(),
        &latest_version,
        &published_at,
    );

    Ok(UpdateCheckResult {
        channel: ch.into(),
        current_version: current,
        latest_version,
        tag_name,
        name,
        body,
        published_at,
        html_url,
        prerelease,
        has_update,
        asset,
        checked_at_ms: crate::models::now_ms(),
    })
}

fn emit_progress(
    app: &AppHandle,
    stage: &str,
    downloaded: u64,
    total: u64,
    message: impl Into<String>,
) {
    let percent = if total > 0 {
        ((downloaded as f64 / total as f64) * 100.0).min(100.0)
    } else {
        0.0
    };
    let _ = app.emit(
        EVENT_UPDATE_PROGRESS,
        json!({
            "stage": stage,
            "downloaded": downloaded,
            "total": total,
            "percent": percent,
            "message": message.into(),
        }),
    );
}

fn extract_exe_from_zip(zip_path: &Path, out_path: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|e| format!("打开更新压缩包失败: {e}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("解析更新压缩包失败: {e}"))?;

    let mut best_idx: Option<(usize, u64)> = None;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("读取压缩包条目失败: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let lower = entry.name().to_ascii_lowercase();
        let is_target = if cfg!(target_os = "windows") {
            lower.ends_with(".exe")
        } else {
            lower.ends_with("astrism") || lower.ends_with(".appimage")
        };
        if !is_target {
            continue;
        }
        let exact_bonus = if lower.ends_with("astrism.exe") || lower.ends_with("/astrism") {
            u64::MAX / 2
        } else {
            0
        };
        let score = entry.size().saturating_add(exact_bonus);
        if best_idx.is_none_or(|(_, s)| score > s) {
            best_idx = Some((i, score));
        }
    }

    let Some((idx, _)) = best_idx else {
        return Err("更新压缩包中未找到可执行文件".into());
    };
    let mut entry = archive
        .by_index(idx)
        .map_err(|e| format!("提取可执行文件失败: {e}"))?;
    let mut out =
        std::fs::File::create(out_path).map_err(|e| format!("创建临时可执行文件失败: {e}"))?;
    std::io::copy(&mut entry, &mut out).map_err(|e| format!("解压可执行文件失败: {e}"))?;
    Ok(())
}

fn extract_worker_from_zip(zip_path: &Path, out_path: &Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(zip_path).map_err(|e|e.to_string())?)
        .map_err(|e|e.to_string())?;
    let mut entry = archive.by_name("aureole.exe").map_err(|_|"更新压缩包缺少 Aureole 执行程序")?;
    let mut out = std::fs::File::create(out_path).map_err(|e|e.to_string())?;
    std::io::copy(&mut entry, &mut out).map_err(|e|e.to_string())?;
    Ok(())
}

fn replace_desktop_and_worker(desktop: &Path, worker: &Path) -> Result<PathBuf,String> {
    let current = std::env::current_exe().map_err(|e|e.to_string())?;
    let installed = current.with_file_name("aureole.exe");
    let staged = current.with_file_name(format!("aureole.new.{}",crate::models::now_ms()));
    let backup = current.with_file_name(format!("aureole.old.{}.exe",crate::models::now_ms()));
    std::fs::copy(worker,&staged).map_err(|e|e.to_string())?;
    let existed=installed.exists();
    if existed {
        if let Err(e)=std::fs::rename(&installed,&backup) {
            let _=std::fs::remove_file(&staged);
            return Err(format!("无法更新 Aureole（如果仍在执行，请先结束当前任务）: {e}"));
        }
    }
    let res=std::fs::rename(&staged,&installed).map_err(|e|e.to_string())
        .and_then(|_|replace_current_binary(desktop));
    if res.is_err() {
        let _=std::fs::remove_file(&installed);
        let _=std::fs::remove_file(&staged);
        if existed {let _=std::fs::rename(&backup,&installed);}
    } else if existed {let _=std::fs::remove_file(&backup);}
    res
}

fn cleanup_old_backups(dir: &Path, stem: &str) {
    let prefix = format!("{stem}.old.");
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with(&prefix) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

fn replace_current_binary(new_bin: &Path) -> Result<PathBuf, String> {
    let current = std::env::current_exe().map_err(|e| format!("无法获取当前程序路径: {e}"))?;
    let parent = current
        .parent()
        .ok_or_else(|| "无法确定程序所在目录".to_string())?;
    let stem = current
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("astrism");
    let ext = current
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    cleanup_old_backups(parent, stem);

    let backup_name = if ext.is_empty() {
        format!("{stem}.old.{}", crate::models::now_ms())
    } else {
        format!("{stem}.old.{}.{ext}", crate::models::now_ms())
    };
    let backup = parent.join(backup_name);

    // Stage next to target first so rename is same-volume atomic.
    let staged = parent.join(format!("{stem}.new.{}", crate::models::now_ms()));
    std::fs::copy(new_bin, &staged)
        .map_err(|e| format!("复制新版本到安装目录失败（请确认目录可写）: {e}"))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755));
    }

    if let Err(e) = std::fs::rename(&current, &backup) {
        let _ = std::fs::remove_file(&staged);
        return Err(format!("重命名旧程序失败: {e}"));
    }
    if let Err(e) = std::fs::rename(&staged, &current) {
        let _ = std::fs::rename(&backup, &current);
        let _ = std::fs::remove_file(&staged);
        return Err(format!("替换为新版本失败，已回滚旧版本: {e}"));
    }
    Ok(current)
}

#[tauri::command]
pub async fn hub_download_and_install_update(
    app: AppHandle,
    download_url: String,
    asset_name: String,
    install_kind: String,
    expected_size: Option<u64>,
) -> Result<Value, String> {
    let url = validate_download_url(&download_url)?;
    let safe_name: String = asset_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe_name = if safe_name.is_empty() {
        "astrism-update.bin".to_string()
    } else {
        safe_name
    };

    let tmp_dir = std::env::temp_dir().join(format!("astrism-update-{}", crate::models::now_ms()));
    std::fs::create_dir_all(&tmp_dir).map_err(|e| format!("创建临时更新目录失败: {e}"))?;
    let download_path = tmp_dir.join(&safe_name);

    emit_progress(&app, "downloading", 0, expected_size.unwrap_or(0), "正在连接下载服务器...");

    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|e| format!("初始化下载客户端失败: {e}"))?;

    let mut resp = client
        .get(url)
        .header("User-Agent", USER_AGENT)
        .send()
        .await
        .map_err(|e| format!("下载更新包失败: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("下载更新包失败: HTTP {}", resp.status()));
    }

    let total = resp.content_length().or(expected_size).unwrap_or(0);
    let mut file = tokio::fs::File::create(&download_path)
        .await
        .map_err(|e| format!("创建临时下载文件失败: {e}"))?;
    let mut downloaded: u64 = 0;
    let mut last_emit: u64 = 0;

    while let Some(bytes) = resp
        .chunk()
        .await
        .map_err(|e| format!("读取更新包数据流失败: {e}"))?
    {
        file.write_all(&bytes)
            .await
            .map_err(|e| format!("写入更新包失败: {e}"))?;
        downloaded += bytes.len() as u64;
        if downloaded.saturating_sub(last_emit) >= 65_536 || (total > 0 && downloaded >= total) {
            last_emit = downloaded;
            emit_progress(&app, "downloading", downloaded, total, "正在下载更新包...");
        }
    }
    file.flush()
        .await
        .map_err(|e| format!("落盘更新包失败: {e}"))?;
    drop(file);

    emit_progress(&app, "installing", total.max(downloaded), total.max(downloaded), "正在安装更新...");

    if install_kind == "installer" {
        #[cfg(target_os = "windows")]
        {
            if safe_name.to_ascii_lowercase().ends_with(".msi") {
                std::process::Command::new("msiexec")
                    .args(["/i", &download_path.to_string_lossy()])
                    .spawn()
                    .map_err(|e| format!("启动 MSI 安装程序失败: {e}"))?;
            } else {
                std::process::Command::new(&download_path)
                    .spawn()
                    .map_err(|e| format!("启动安装程序失败: {e}"))?;
            }
        }
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("open")
                .arg(&download_path)
                .spawn()
                .map_err(|e| format!("打开安装包失败: {e}"))?;
        }
        emit_progress(&app, "restarting", total.max(downloaded), total.max(downloaded), "已启动安装程序，正在退出当前实例...");
        let app_exit = app.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(400)).await;
            app_exit.exit(0);
        });
        return Ok(json!({ "status": "installer_launched", "path": download_path }));
    }

    let installed_path = if install_kind == "zip" {
        emit_progress(&app, "extracting", total.max(downloaded), total.max(downloaded), "正在解压更新包...");
        let extracted = tmp_dir.join(if cfg!(target_os = "windows") {"astrism-extracted.exe"} else {"astrism-extracted"});
        extract_exe_from_zip(&download_path, &extracted)?;
        if cfg!(target_os = "windows") {
            let worker = tmp_dir.join("aureole.exe");
            extract_worker_from_zip(&download_path, &worker)?;
            replace_desktop_and_worker(&extracted, &worker)?
        } else {
            replace_current_binary(&extracted)?
        }
    } else {
        replace_current_binary(&download_path)?
    };
    let _ = std::fs::remove_dir_all(&tmp_dir);

    emit_progress(&app, "restarting", total.max(downloaded), total.max(downloaded), "更新完成，正在重启 Astrism...");

    let relaunch_path = installed_path.clone();
    let app_exit = app.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(350)).await;
        let _ = std::process::Command::new(&relaunch_path).spawn();
        tokio::time::sleep(Duration::from_millis(150)).await;
        app_exit.exit(0);
    });

    Ok(json!({ "status": "restarting", "path": installed_path }))
}

#[tauri::command]
pub async fn hub_open_release_url(url: String) -> Result<(), String> {
    let parsed = url::Url::parse(url.trim()).map_err(|e| format!("无效链接: {e}"))?;
    if parsed.scheme() != "https" || parsed.host_str() != Some("github.com") {
        return Err("仅允许打开 GitHub Release 页面".into());
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", parsed.as_str()])
            .spawn()
            .map_err(|e| format!("打开浏览器失败: {e}"))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(parsed.as_str())
            .spawn()
            .map_err(|e| format!("打开浏览器失败: {e}"))?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(parsed.as_str())
            .spawn()
            .map_err(|e| format!("打开浏览器失败: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_and_ci_timestamp_comparison_prevents_downgrades() {
        // Stable Release channel comparisons
        assert!(is_newer_release("release", "0.0.2-alpha", "", 0, "0.0.2", ""));
        assert!(is_newer_release("release", "0.0.2", "", 0, "v0.0.3", ""));
        assert!(!is_newer_release("release", "0.0.3", "", 0, "v0.0.2", ""));
        assert!(!is_newer_release("release", "0.0.3", "", 0, "v0.0.3-8ac5fcf", ""));

        // Same commit SHA must never prompt an update
        assert!(!is_newer_release(
            "ci",
            "0.0.2-alpha-152-g0016335",
            "0016335",
            1_767_100_000,
            "v0.0.3-0016335",
            "2026-12-30T20:00:00Z"
        ));

        // Older CI hash release must NOT prompt update even if hash sorts higher ("8ac5fcf" > "2b9c8f8")
        // 2026-12-20T00:00:00Z = 1797724800, 2026-12-30T00:00:00Z = 1798588800
        assert!(!is_newer_release(
            "ci",
            "0.0.3-2b9c8f8",
            "2b9c8f8",
            1_798_588_800,
            "v0.0.3-8ac5fcf",
            "2026-12-20T00:00:00Z"
        ));

        // Newer CI hash release published AFTER current commit DOES prompt update even if hash sorts lower
        assert!(is_newer_release(
            "ci",
            "0.0.3-8ac5fcf",
            "8ac5fcf",
            1_797_724_800,
            "v0.0.3-2b9c8f8",
            "2026-12-30T00:00:00Z"
        ));
    }

    #[test]
    fn asset_picker_prefers_portable_exe_then_zip_then_installer_on_windows() {
        let assets = vec![
            json!({"name": "astrism-macos-arm64.dmg", "browser_download_url": "https://github.com/a/b/1", "size": 100}),
            json!({"name": "aureole.exe", "browser_download_url": "https://github.com/a/b/0", "size": 500}),
            json!({"name": "astrism-x64-setup.exe", "browser_download_url": "https://github.com/a/b/2", "size": 200}),
            json!({"name": "astrism-windows-x64.zip", "browser_download_url": "https://github.com/a/b/3", "size": 300}),
            json!({"name": "astrism-windows-x64-portable.exe", "browser_download_url": "https://github.com/a/b/4", "size": 400}),
        ];
        let picked = pick_release_asset(&assets, "windows", "x86_64").unwrap();
        assert_eq!(picked.name, "astrism-windows-x64-portable.exe");
        assert_eq!(picked.install_kind, "portable_exe");

        let zip_only = vec![
            json!({"name": "astrism-windows-x64.zip", "browser_download_url": "https://github.com/a/b/3", "size": 300}),
            json!({"name": "astrism-x64-setup.exe", "browser_download_url": "https://github.com/a/b/2", "size": 200}),
        ];
        let picked_zip = pick_release_asset(&zip_only, "windows", "x86_64").unwrap();
        assert_eq!(picked_zip.install_kind, "zip");
        let mut both = assets;
        both.push(json!({"name":"astrism-aureole-windows-x64-portable.zip","browser_download_url":"https://github.com/a/b/5","size":900}));
        assert_eq!(pick_release_asset(&both,"windows","x86_64").unwrap().name,"astrism-aureole-windows-x64-portable.zip");
    }

    #[test]
    fn download_url_allowlist_blocks_untrusted_hosts() {
        assert!(validate_download_url("https://github.com/Zhiyuanzion/Astrism/releases/download/v0.1.0/astrism.exe").is_ok());
        assert!(validate_download_url("https://objects.githubusercontent.com/github-production-release-asset/123").is_ok());
        assert!(validate_download_url("http://github.com/Zhiyuanzion/Astrism/releases/download/v0.1.0/astrism.exe").is_err());
        assert!(validate_download_url("https://evil.example.com/astrism.exe").is_err());
    }
}

//! CodeBuddy daily check-in and local multi-account profile vault.
use astrism_adapter_runtime::{home_dir_path, Reply};
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DEFAULT_DOMAIN: &str = "www.codebuddy.cn";
const CHECKIN_PATH: &str = "/v2/billing/meter/daily-checkin";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Vault {
    #[serde(default)]
    accounts: Vec<StoredAccount>,
    #[serde(default)]
    last_auto_checkin_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredAccount {
    uid: String,
    nickname: String,
    #[serde(default)]
    label: String,
    domain: String,
    saved_at: u64,
    #[serde(default)]
    last_checkin_date: Option<String>,
    #[serde(default)]
    last_checkin_status: Option<String>,
    #[serde(default)]
    last_checkin_msg: Option<String>,
    auth_data: Value,
}

#[derive(Debug, Clone)]
struct AccountMeta {
    uid: String,
    nickname: String,
    domain: String,
    access_token: String,
    expires_at: Option<u64>,
    last_refresh_time: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CheckinOutcome {
    uid: String,
    nickname: String,
    status: String,
    checked_in_today: bool,
    already_checked_in: bool,
    skipped: bool,
    msg: String,
    date: String,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn today_date() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

pub(super) fn auth_file_path() -> PathBuf {
    #[cfg(windows)]
    {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir_path().join("AppData").join("Local"));
        base.join("CodeBuddyExtension")
            .join("Data")
            .join("Public")
            .join("auth")
            .join("Tencent-Cloud.coding-copilot.info")
    }
    #[cfg(target_os = "macos")]
    {
        home_dir_path()
            .join("Library")
            .join("Application Support")
            .join("CodeBuddyExtension")
            .join("Data")
            .join("Public")
            .join("auth")
            .join("Tencent-Cloud.coding-copilot.info")
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir_path().join(".local").join("share"));
        base.join("CodeBuddyExtension")
            .join("Data")
            .join("Public")
            .join("auth")
            .join("Tencent-Cloud.coding-copilot.info")
    }
}

pub(super) fn vault_file_path() -> PathBuf {
    home_dir_path()
        .join(".codebuddy")
        .join("astrism-accounts.json")
}

fn atomic_write_json(path: &Path, value: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| format!("序列化 JSON 失败: {e}"))?;
    let tmp = path.with_extension(format!("tmp.{}", now_ms()));
    fs::write(&tmp, bytes).map_err(|e| format!("写入临时文件失败: {e}"))?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("替换目标文件失败: {e}")
    })
}

fn load_vault(path: &Path) -> Vault {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vault>(&s).ok())
        .unwrap_or_default()
}

fn save_vault(path: &Path, vault: &Vault) -> Result<(), String> {
    let val = serde_json::to_value(vault).map_err(|e| format!("序列化账号库失败: {e}"))?;
    atomic_write_json(path, &val)
}

fn read_auth_json(path: &Path) -> Option<Value> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str::<Value>(&raw).ok()
}

fn normalize_domain(raw: Option<&str>) -> String {
    let s = raw.unwrap_or("").trim();
    if s.is_empty() {
        return DEFAULT_DOMAIN.to_owned();
    }
    let stripped = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(s);
    let host = stripped.split('/').next().unwrap_or("").trim();
    if host.is_empty() {
        DEFAULT_DOMAIN.to_owned()
    } else {
        host.to_owned()
    }
}

fn checkin_url(domain: &str) -> String {
    format!("https://{}{}", normalize_domain(Some(domain)), CHECKIN_PATH)
}

fn extract_meta(raw: &Value) -> Result<AccountMeta, String> {
    let uid = raw["account"]["uid"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("未在 CodeBuddy 登录信息中找到有效 uid")?
        .to_owned();
    let nickname = raw["account"]["nickname"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&uid)
        .to_owned();
    let access_token = raw["auth"]["accessToken"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("未在 CodeBuddy 登录信息中找到 accessToken，请先运行 codebuddy 登录")?
        .to_owned();
    let domain = normalize_domain(
        raw["auth"]["domain"]
            .as_str()
            .or_else(|| raw["account"]["sso"]["domain"].as_str()),
    );
    let expires_at = raw["auth"]["expiresAt"].as_u64();
    let last_refresh_time = raw["auth"]["lastRefreshTime"].as_u64();
    Ok(AccountMeta {
        uid,
        nickname,
        domain,
        access_token,
        expires_at,
        last_refresh_time,
    })
}

fn sync_active_into_vault(vault: &mut Vault, active_raw: &Value) -> bool {
    let Ok(meta) = extract_meta(active_raw) else {
        return false;
    };
    let Some(existing) = vault.accounts.iter_mut().find(|a| a.uid == meta.uid) else {
        return false;
    };
    let old_refresh = existing.auth_data["auth"]["lastRefreshTime"].as_u64().unwrap_or(0);
    let new_refresh = meta.last_refresh_time.unwrap_or(0);
    let old_exp = existing.auth_data["auth"]["expiresAt"].as_u64().unwrap_or(0);
    let new_exp = meta.expires_at.unwrap_or(0);
    if new_refresh > old_refresh || new_exp > old_exp {
        existing.auth_data = active_raw.clone();
        existing.nickname = meta.nickname;
        existing.domain = meta.domain;
        return true;
    }
    false
}

fn sanitize_current(active_raw: Option<&Value>, vault: &Vault, today: &str) -> Value {
    let Some(raw) = active_raw else {
        return Value::Null;
    };
    let Ok(meta) = extract_meta(raw) else {
        return Value::Null;
    };
    let stored = vault.accounts.iter().find(|a| a.uid == meta.uid);
    let expired = meta.expires_at.map(|e| e <= now_ms()).unwrap_or(false);
    let checked_in_today = stored
        .and_then(|s| s.last_checkin_date.as_deref())
        .map(|d| d == today)
        .unwrap_or(false);
    json!({
        "uid": meta.uid,
        "nickname": meta.nickname,
        "label": stored.map(|s| s.label.as_str()).unwrap_or(""),
        "domain": meta.domain,
        "expiresAt": meta.expires_at,
        "expired": expired,
        "saved": stored.is_some(),
        "checkedInToday": checked_in_today,
        "lastCheckinDate": stored.and_then(|s| s.last_checkin_date.clone()),
        "lastCheckinStatus": stored.and_then(|s| s.last_checkin_status.clone()),
        "lastCheckinMsg": stored.and_then(|s| s.last_checkin_msg.clone()),
    })
}

fn build_state_json(auth_path: &Path, vault_path: &Path) -> Value {
    let today = today_date();
    let active_raw = read_auth_json(auth_path);
    let mut vault = load_vault(vault_path);
    if let Some(raw) = active_raw.as_ref() {
        if sync_active_into_vault(&mut vault, raw) {
            let _ = save_vault(vault_path, &vault);
        }
    }
    let active_uid = active_raw
        .as_ref()
        .and_then(|r| extract_meta(r).ok())
        .map(|m| m.uid);
    let now = now_ms();
    let accounts: Vec<Value> = vault
        .accounts
        .iter()
        .map(|acc| {
            let expires_at = acc.auth_data["auth"]["expiresAt"].as_u64();
            let expired = expires_at.map(|e| e <= now).unwrap_or(false);
            let active = active_uid.as_deref() == Some(acc.uid.as_str());
            let checked_in_today = acc.last_checkin_date.as_deref() == Some(today.as_str());
            json!({
                "uid": acc.uid,
                "nickname": acc.nickname,
                "label": acc.label,
                "domain": acc.domain,
                "savedAt": acc.saved_at,
                "expiresAt": expires_at,
                "expired": expired,
                "active": active,
                "checkedInToday": checked_in_today,
                "lastCheckinDate": acc.last_checkin_date,
                "lastCheckinStatus": acc.last_checkin_status,
                "lastCheckinMsg": acc.last_checkin_msg,
            })
        })
        .collect();
    json!({
        "today": today,
        "authPath": auth_path.to_string_lossy(),
        "current": sanitize_current(active_raw.as_ref(), &vault, &today),
        "accounts": accounts,
    })
}

fn upsert_account(vault: &mut Vault, raw: Value, label_override: Option<&str>) -> Result<AccountMeta, String> {
    let meta = extract_meta(&raw)?;
    let trimmed_label = label_override.map(str::trim);
    if let Some(existing) = vault.accounts.iter_mut().find(|a| a.uid == meta.uid) {
        existing.nickname = meta.nickname.clone();
        existing.domain = meta.domain.clone();
        existing.saved_at = now_ms();
        existing.auth_data = raw;
        if let Some(lbl) = trimmed_label.filter(|s| !s.is_empty()) {
            existing.label = lbl.to_owned();
        }
    } else {
        vault.accounts.push(StoredAccount {
            uid: meta.uid.clone(),
            nickname: meta.nickname.clone(),
            label: trimmed_label.unwrap_or("").to_owned(),
            domain: meta.domain.clone(),
            saved_at: now_ms(),
            last_checkin_date: None,
            last_checkin_status: None,
            last_checkin_msg: None,
            auth_data: raw,
        });
    }
    Ok(meta)
}

fn save_current_account_at(auth_path: &Path, vault_path: &Path, label: Option<&str>) -> Result<Value, String> {
    let raw = read_auth_json(auth_path)
        .ok_or("未找到 CodeBuddy 本地登录凭证，请先在终端运行 codebuddy 完成登录")?;
    let mut vault = load_vault(vault_path);
    upsert_account(&mut vault, raw, label)?;
    save_vault(vault_path, &vault)?;
    Ok(build_state_json(auth_path, vault_path))
}

fn switch_account_at(auth_path: &Path, vault_path: &Path, target_uid: &str) -> Result<Value, String> {
    let uid = target_uid.trim();
    if uid.is_empty() {
        return Err("缺少目标账号 uid".into());
    }
    let mut vault = load_vault(vault_path);
    // Backup currently active account if it isn't in the vault yet so switching never loses it.
    if let Some(active_raw) = read_auth_json(auth_path) {
        if let Ok(active_meta) = extract_meta(&active_raw) {
            if !vault.accounts.iter().any(|a| a.uid == active_meta.uid) {
                let _ = upsert_account(&mut vault, active_raw, None);
            } else {
                sync_active_into_vault(&mut vault, &active_raw);
            }
        }
    }
    let target_auth = vault
        .accounts
        .iter()
        .find(|a| a.uid == uid)
        .map(|a| a.auth_data.clone())
        .ok_or("未在已保存账号列表中找到目标账号")?;
    save_vault(vault_path, &vault)?;
    atomic_write_json(auth_path, &target_auth)?;
    Ok(build_state_json(auth_path, vault_path))
}

fn rotate_account_at(auth_path: &Path, vault_path: &Path) -> Result<Value, String> {
    let mut vault = load_vault(vault_path);
    let active_uid = if let Some(active_raw) = read_auth_json(auth_path) {
        if let Ok(meta) = extract_meta(&active_raw) {
            if !vault.accounts.iter().any(|a| a.uid == meta.uid) {
                let _ = upsert_account(&mut vault, active_raw, None);
                save_vault(vault_path, &vault)?;
            } else if sync_active_into_vault(&mut vault, &active_raw) {
                save_vault(vault_path, &vault)?;
            }
            Some(meta.uid)
        } else {
            None
        }
    } else {
        None
    };

    if vault.accounts.len() < 2 {
        return Err("至少需要保存 2 个账号才能轮换（请先在终端登录另一个账号并点击「保存当前账号」）".into());
    }
    let next_idx = match active_uid
        .as_deref()
        .and_then(|u| vault.accounts.iter().position(|a| a.uid == u))
    {
        Some(idx) => (idx + 1) % vault.accounts.len(),
        None => 0,
    };
    let next_uid = vault.accounts[next_idx].uid.clone();
    let next_name = if vault.accounts[next_idx].label.is_empty() {
        vault.accounts[next_idx].nickname.clone()
    } else {
        vault.accounts[next_idx].label.clone()
    };
    let state = switch_account_at(auth_path, vault_path, &next_uid)?;
    Ok(json!({
        "switchedUid": next_uid,
        "switchedName": next_name,
        "state": state,
    }))
}

fn delete_account_at(auth_path: &Path, vault_path: &Path, target_uid: &str) -> Result<Value, String> {
    let uid = target_uid.trim();
    if uid.is_empty() {
        return Err("缺少目标账号 uid".into());
    }
    let mut vault = load_vault(vault_path);
    let before = vault.accounts.len();
    vault.accounts.retain(|a| a.uid != uid);
    if vault.accounts.len() == before {
        return Err("未找到要删除的账号".into());
    }
    save_vault(vault_path, &vault)?;
    Ok(build_state_json(auth_path, vault_path))
}

fn parse_checkin_response(
    uid: &str,
    nickname: &str,
    http_status: u16,
    body_text: &str,
    date: &str,
) -> CheckinOutcome {
    let parsed = serde_json::from_str::<Value>(body_text).ok();
    let code = parsed.as_ref().and_then(|v| v["code"].as_i64());
    let server_msg = parsed
        .as_ref()
        .and_then(|v| v["msg"].as_str().or_else(|| v["message"].as_str()))
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if code == Some(10001) {
        return CheckinOutcome {
            uid: uid.to_owned(),
            nickname: nickname.to_owned(),
            status: "already".into(),
            checked_in_today: true,
            already_checked_in: true,
            skipped: false,
            msg: server_msg.unwrap_or("今天已签到，请明天再来").to_owned(),
            date: date.to_owned(),
        };
    }

    if (200..300).contains(&http_status) && (code.is_none() || code == Some(0)) {
        return CheckinOutcome {
            uid: uid.to_owned(),
            nickname: nickname.to_owned(),
            status: "ok".into(),
            checked_in_today: true,
            already_checked_in: false,
            skipped: false,
            msg: server_msg.unwrap_or("今日签到成功").to_owned(),
            date: date.to_owned(),
        };
    }

    let fallback = if http_status == 401 || http_status == 403 {
        "登录凭证已失效，请重新登录 CodeBuddy CLI".to_owned()
    } else {
        format!("签到失败 (HTTP {http_status})")
    };
    CheckinOutcome {
        uid: uid.to_owned(),
        nickname: nickname.to_owned(),
        status: "error".into(),
        checked_in_today: false,
        already_checked_in: false,
        skipped: false,
        msg: server_msg.map(str::to_owned).unwrap_or(fallback),
        date: date.to_owned(),
    }
}

async fn perform_checkin_request(meta: &AccountMeta, date: &str) -> CheckinOutcome {
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return CheckinOutcome {
                uid: meta.uid.clone(),
                nickname: meta.nickname.clone(),
                status: "error".into(),
                checked_in_today: false,
                already_checked_in: false,
                skipped: false,
                msg: format!("初始化 HTTP 客户端失败: {e}"),
                date: date.to_owned(),
            };
        }
    };

    let url = checkin_url(&meta.domain);
    let resp = client
        .post(&url)
        .header("Authorization", format!("Bearer {}", meta.access_token))
        .header("Content-Type", "application/json")
        .header("X-User-Id", &meta.uid)
        .header("X-Domain", &meta.domain)
        .header("X-Product", "SaaS")
        .body("{}")
        .send()
        .await;

    match resp {
        Ok(r) => {
            let status = r.status().as_u16();
            let text = r.text().await.unwrap_or_default();
            parse_checkin_response(&meta.uid, &meta.nickname, status, &text, date)
        }
        Err(e) => CheckinOutcome {
            uid: meta.uid.clone(),
            nickname: meta.nickname.clone(),
            status: "error".into(),
            checked_in_today: false,
            already_checked_in: false,
            skipped: false,
            msg: format!("请求签到接口失败: {e}"),
            date: date.to_owned(),
        },
    }
}

fn record_checkin_outcome(vault: &mut Vault, outcome: &CheckinOutcome) {
    if let Some(acc) = vault.accounts.iter_mut().find(|a| a.uid == outcome.uid) {
        if outcome.checked_in_today {
            acc.last_checkin_date = Some(outcome.date.clone());
        }
        acc.last_checkin_status = Some(outcome.status.clone());
        acc.last_checkin_msg = Some(outcome.msg.clone());
    }
}

async fn run_checkin(params: &Value) -> Reply {
    let auth_path = auth_file_path();
    let vault_path = vault_file_path();
    let today = today_date();
    let auto = params["auto"].as_bool().unwrap_or(false);
    let target_uid = params["uid"].as_str().map(str::trim).filter(|s| !s.is_empty());

    let mut vault = load_vault(&vault_path);
    let raw = if let Some(uid) = target_uid {
        vault
            .accounts
            .iter()
            .find(|a| a.uid == uid)
            .map(|a| a.auth_data.clone())
            .ok_or("未找到指定的已保存账号")?
    } else {
        read_auth_json(&auth_path)
            .ok_or("未找到 CodeBuddy 本地登录凭证，请先在终端运行 codebuddy 登录")?
    };

    let meta = extract_meta(&raw)?;
    if target_uid.is_none() && !vault.accounts.iter().any(|a| a.uid == meta.uid) {
        // Auto-save current active account on first check-in so daily status is persisted.
        let _ = upsert_account(&mut vault, raw.clone(), None);
    }

    if auto {
        let already = vault
            .accounts
            .iter()
            .find(|a| a.uid == meta.uid)
            .and_then(|a| a.last_checkin_date.as_deref())
            == Some(today.as_str());
        if already {
            let outcome = CheckinOutcome {
                uid: meta.uid.clone(),
                nickname: meta.nickname.clone(),
                status: "already".into(),
                checked_in_today: true,
                already_checked_in: true,
                skipped: true,
                msg: "今日已签到".into(),
                date: today,
            };
            return Ok(json!({
                "result": outcome,
                "state": build_state_json(&auth_path, &vault_path),
            }));
        }
    }

    let outcome = perform_checkin_request(&meta, &today).await;
    record_checkin_outcome(&mut vault, &outcome);
    if auto && outcome.checked_in_today {
        vault.last_auto_checkin_date = Some(today.clone());
    }
    let _ = save_vault(&vault_path, &vault);
    Ok(json!({
        "result": outcome,
        "state": build_state_json(&auth_path, &vault_path),
    }))
}

async fn run_checkin_all(params: &Value) -> Reply {
    let auth_path = auth_file_path();
    let vault_path = vault_file_path();
    let today = today_date();
    let force = params["force"].as_bool().unwrap_or(false);

    let mut vault = load_vault(&vault_path);
    if let Some(active_raw) = read_auth_json(&auth_path) {
        if let Ok(meta) = extract_meta(&active_raw) {
            if !vault.accounts.iter().any(|a| a.uid == meta.uid) {
                let _ = upsert_account(&mut vault, active_raw, None);
            } else {
                sync_active_into_vault(&mut vault, &active_raw);
            }
        }
    }

    if vault.accounts.is_empty() {
        return Err("没有可签到的账号，请先登录 CodeBuddy CLI".into());
    }

    let snapshot: Vec<(String, Option<String>, Value)> = vault
        .accounts
        .iter()
        .map(|a| (a.uid.clone(), a.last_checkin_date.clone(), a.auth_data.clone()))
        .collect();

    let mut results = Vec::with_capacity(snapshot.len());
    for (uid, last_date, raw) in snapshot {
        let Ok(meta) = extract_meta(&raw) else {
            continue;
        };
        if !force && last_date.as_deref() == Some(today.as_str()) {
            results.push(CheckinOutcome {
                uid,
                nickname: meta.nickname,
                status: "already".into(),
                checked_in_today: true,
                already_checked_in: true,
                skipped: true,
                msg: "今日已签到".into(),
                date: today.clone(),
            });
            continue;
        }
        let outcome = perform_checkin_request(&meta, &today).await;
        record_checkin_outcome(&mut vault, &outcome);
        results.push(outcome);
    }

    let _ = save_vault(&vault_path, &vault);
    Ok(json!({
        "results": results,
        "state": build_state_json(&auth_path, &vault_path),
    }))
}

pub(super) async fn handle_command(command: &str, params: &Value) -> Option<Reply> {
    match command {
        "accounts_state" => Some(Ok(build_state_json(&auth_file_path(), &vault_file_path()))),
        "save_account" => Some(save_current_account_at(
            &auth_file_path(),
            &vault_file_path(),
            params["label"].as_str(),
        )),
        "switch_account" => Some(switch_account_at(
            &auth_file_path(),
            &vault_file_path(),
            params["uid"].as_str().unwrap_or(""),
        )),
        "rotate_account" => Some(rotate_account_at(&auth_file_path(), &vault_file_path())),
        "delete_account" => Some(delete_account_at(
            &auth_file_path(),
            &vault_file_path(),
            params["uid"].as_str().unwrap_or(""),
        )),
        "checkin" => Some(run_checkin(params).await),
        "checkin_all" => Some(run_checkin_all(params).await),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_auth(uid: &str, nickname: &str, token: &str) -> Value {
        json!({
            "account": {
                "uid": uid,
                "nickname": nickname,
                "sso": { "domain": "www.codebuddy.cn" }
            },
            "auth": {
                "accessToken": token,
                "domain": "www.codebuddy.cn",
                "expiresAt": now_ms() + 3_600_000,
                "lastRefreshTime": now_ms()
            }
        })
    }

    #[test]
    fn normalizes_checkin_url() {
        assert_eq!(
            checkin_url(""),
            "https://www.codebuddy.cn/v2/billing/meter/daily-checkin"
        );
        assert_eq!(
            checkin_url("https://www.codebuddy.cn/"),
            "https://www.codebuddy.cn/v2/billing/meter/daily-checkin"
        );
        assert_eq!(
            checkin_url("copilot.tencent.com"),
            "https://copilot.tencent.com/v2/billing/meter/daily-checkin"
        );
    }

    #[test]
    fn parses_checkin_responses() {
        let already = parse_checkin_response(
            "u1",
            "Alice",
            400,
            r#"{"code":10001,"msg":"今天已签到，请明天再来"}"#,
            "2027-01-02",
        );
        assert_eq!(already.status, "already");
        assert!(already.checked_in_today);
        assert!(already.already_checked_in);

        let ok = parse_checkin_response(
            "u1",
            "Alice",
            200,
            r#"{"code":0,"msg":"签到成功"}"#,
            "2027-01-02",
        );
        assert_eq!(ok.status, "ok");
        assert!(ok.checked_in_today);
        assert!(!ok.already_checked_in);

        let unauth = parse_checkin_response("u1", "Alice", 401, "", "2027-01-02");
        assert_eq!(unauth.status, "error");
        assert!(!unauth.checked_in_today);
    }

    #[test]
    fn saves_switches_rotates_and_sanitizes_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let auth_path = dir.path().join("Tencent-Cloud.coding-copilot.info");
        let vault_path = dir.path().join("astrism-accounts.json");

        atomic_write_json(&auth_path, &sample_auth("uid-a", "Account A", "secret-token-a")).unwrap();
        let s1 = save_current_account_at(&auth_path, &vault_path, Some("主号")).unwrap();
        assert_eq!(s1["accounts"].as_array().unwrap().len(), 1);
        assert!(!s1.to_string().contains("secret-token-a"));

        atomic_write_json(&auth_path, &sample_auth("uid-b", "Account B", "secret-token-b")).unwrap();
        let s2 = save_current_account_at(&auth_path, &vault_path, Some("备用号")).unwrap();
        assert_eq!(s2["accounts"].as_array().unwrap().len(), 2);
        assert_eq!(s2["current"]["uid"], "uid-b");

        let rot = rotate_account_at(&auth_path, &vault_path).unwrap();
        assert_eq!(rot["switchedUid"], "uid-a");
        let active_after = read_auth_json(&auth_path).unwrap();
        assert_eq!(active_after["account"]["uid"], "uid-a");
        assert_eq!(active_after["auth"]["accessToken"], "secret-token-a");

        let after_del = delete_account_at(&auth_path, &vault_path, "uid-b").unwrap();
        assert_eq!(after_del["accounts"].as_array().unwrap().len(), 1);
    }
}

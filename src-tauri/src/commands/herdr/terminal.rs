//! Terminal addresses can be recycled after a Herdr restart. Bind each
//! operation to the instance seen in the list, on the same RPC connection
//! as the final identity check. Never reconnect and replay a mutation.
use super::*;
use std::hash::{DefaultHasher, Hash, Hasher};

// hc 0.1.23 calls the emulator type "identity". Its durable identifiers
// are hello.core.id and the core-local terminal address. A peer's display
// name can change, so resolve it to the backing core ID before using it.
fn route(address: &str, machines: &Value) -> Option<String> {
    let Some((name, tid)) = address.split_once('/') else {
        return Some(address.to_owned());
    };
    if tid.is_empty() || tid.contains('/') {
        return None;
    }
    let mut found = machines
        .as_array()?
        .iter()
        .filter(|m| m["name"] == name || m["id"] == name);
    let machine = found.next()?;
    if found.next().is_some() || machine["state"] != "connected" {
        return None;
    }
    let peer = machine["id"].as_str()?.trim();
    if peer.is_empty() || peer.contains('/') {
        return None;
    }
    Some(format!("{peer}/{tid}"))
}

pub(super) fn instance(conn: &RpcConn, term: &Value, machines: &Value) -> Option<String> {
    let address = term["address"].as_str()?;
    let created = term["created_ms"].as_u64().filter(|stamp| *stamp != 0)?;
    if validate_terminal_id(address).ok()? != address
        || term["labels"]["panel"] == acp_transport::RELAY_PANEL
    {
        return None;
    }
    let core = conn.core_id.as_deref().filter(|id| !id.trim().is_empty())?;
    // This is an opaque local comparison key, not an authorization credential.
    let mut key = DefaultHasher::new();
    (
        &conn.target,
        core,
        route(address, machines)?,
        created,
        term["cwd"].as_str(),
    )
        .hash(&mut key);
    Some(format!("{:016x}", key.finish()))
}

#[derive(Debug, Serialize)]
pub struct TerminalError {
    pub message: String,
    // Once a request has been handed to RPC, a lost reply proves nothing
    // about execution. The composer may restore only a preflight rejection.
    pub attempted: bool,
}

impl From<String> for TerminalError {
    fn from(message: String) -> Self {
        Self {
            message,
            attempted: false,
        }
    }
}

impl HerdClient {
    async fn terminal_facts(
        &self,
        conn: &RpcConn,
        address: &str,
        instance_id: &str,
        machines: &Value,
    ) -> Result<Value, String> {
        let target = route(address, machines).ok_or("终端所在机器已断开或标识不明确")?;
        let info = self
            .call(
                conn,
                "terminal.get",
                json!({"terminal":target}),
                Duration::from_secs(10),
            )
            .await?;
        if info["address"] != address
            || instance(conn, &info, machines).as_deref() != Some(instance_id)
        {
            return Err("终端实例已变化，请刷新后核对项目".into());
        }
        Ok(info)
    }

    async fn terminal_machines(&self, conn: &RpcConn, address: &str) -> Result<Value, String> {
        validate_terminal_id(address)?;
        if !address.contains('/') {
            return Ok(Value::Null);
        }
        let result = self
            .call(conn, "machine.list", json!({}), Duration::from_secs(8))
            .await?;
        Ok(result["machines"].clone())
    }

    async fn checked_screen(
        &self,
        conn: &RpcConn,
        address: &str,
        instance_id: &str,
        lines: u32,
    ) -> Result<(Value, String), String> {
        let machines = self.terminal_machines(conn, address).await?;
        self.terminal_facts(conn, address, instance_id, &machines)
            .await?;
        let target = route(address, &machines).ok_or("终端机器不可用")?;
        let data = self
            .call(
                conn,
                "terminal.read",
                json!({"terminal":target,"lines":lines}),
                Duration::from_secs(15),
            )
            .await?;
        // Do not publish a screen if its owner changed during the read.
        let info = self
            .terminal_facts(conn, address, instance_id, &machines)
            .await?;
        let text = data["text"].as_str().ok_or("终端屏幕数据无效")?;
        Ok((info, text.to_owned()))
    }

    async fn checked_action(
        &self,
        conn: &RpcConn,
        instance_id: &str,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, TerminalError> {
        let address = validate_terminal_id(params["terminal"].as_str().unwrap_or_default())?;
        let machines = self.terminal_machines(conn, address).await?;
        let info = self
            .terminal_facts(conn, address, instance_id, &machines)
            .await?;
        if info["state"] != "live" {
            return Err("终端已结束，请刷新后核对项目".to_string().into());
        }
        let target = route(address, &machines).ok_or_else(|| "终端机器不可用".to_string())?;
        let mut params = params;
        params["terminal"] = Value::String(target);
        self.call(conn, method, params, timeout)
            .await
            .map_err(|message| TerminalError {
                message,
                attempted: true,
            })
    }
}

pub(in crate::commands) async fn action(
    state: &AppState,
    instance_id: Option<String>,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, TerminalError> {
    let instance_id = instance_id
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "无法核对终端实例，请刷新终端列表".to_string())?;
    let configured = state.config.read().await.herdr_hc_path.clone();
    let target = HerdrTarget::current(&configured);
    let conn = state.herdr.connection(&target, method, &params).await?;
    state
        .herdr
        .checked_action(&conn, &instance_id, method, params, timeout)
        .await
}

pub(super) async fn screen(
    state: &AppState,
    terminal: &str,
    instance_id: &str,
    lines: u32,
) -> Result<(Value, String), String> {
    let configured = state.config.read().await.herdr_hc_path.clone();
    let target = HerdrTarget::current(&configured);
    let conn = state
        .herdr
        .connection(&target, "terminal.read", &json!({}))
        .await?;
    state
        .herdr
        .checked_screen(&conn, terminal, instance_id, lines)
        .await
}

pub(super) async fn facts(
    state: &AppState,
    terminal: &str,
    instance_id: &str,
) -> Result<Value, String> {
    let configured = state.config.read().await.herdr_hc_path.clone();
    let target = HerdrTarget::current(&configured);
    let conn = state
        .herdr
        .connection(&target, "terminal.get", &json!({}))
        .await?;
    let machines = state.herdr.terminal_machines(&conn, terminal).await?;
    state
        .herdr
        .terminal_facts(&conn, terminal, instance_id, &machines)
        .await
}

#[cfg(all(test, unix))]
#[path = "terminal_integration.rs"]
mod integration;

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    fn live() -> Value {
        json!({"address":"t7", "created_ms":123, "state":"live", "cwd":"C:/work", "labels":{}})
    }

    #[tokio::test]
    async fn identity_tracks_core_machine_directory_and_birth_not_emulator_brand() {
        let (mut conn, _server) = super::super::tests::rpc_pair();
        let mut term = live();
        let id = instance(&conn, &term, &Value::Null).unwrap();
        term["status"] = json!({"state":"working"});
        term["identity"] = json!("xterm");
        assert_eq!(instance(&conn, &term, &Value::Null), Some(id.clone()));
        conn.core_id = Some("another-core".into());
        assert_ne!(instance(&conn, &term, &Value::Null), Some(id));
        conn.core_id = None;
        assert!(instance(&conn, &term, &Value::Null).is_none());
        conn.core_id = Some("core-a".into());
        term["address"] = json!("old/t7");
        let peer = |name: &str, id: &str| json!([{"name":name,"id":id,"state":"connected"}]);
        let first = instance(&conn, &term, &peer("old", "same-core")).unwrap();
        term["address"] = json!("new/t7");
        assert_eq!(
            instance(&conn, &term, &peer("new", "same-core")),
            Some(first.clone())
        );
        assert_ne!(
            instance(&conn, &term, &peer("new", "other-core")),
            Some(first)
        );
        assert!(instance(&conn, &term, &Value::Null).is_none());
        term["created_ms"] = Value::Null;
        assert!(instance(&conn, &term, &peer("new", "same-core")).is_none());
    }

    #[tokio::test]
    async fn late_screen_must_still_belong_to_verified_terminal() {
        for change in [false, true] {
            let client = HerdClient::default();
            let (conn, server) = super::super::tests::rpc_pair();
            let id = instance(&conn, &live(), &Value::Null).unwrap();
            let read = client.checked_screen(&conn, "t7", &id, 500);
            let respond = async move {
                let mut server = BufReader::new(server);
                for i in 0..3 {
                    let mut line = String::new();
                    server.read_line(&mut line).await.unwrap();
                    let req: Value = serde_json::from_str(&line).unwrap();
                    assert_eq!(req["params"]["terminal"], "t7");
                    let result = if i == 1 {
                        assert_eq!(req["method"], "terminal.read");
                        json!({"text":"screen for t7"})
                    } else {
                        assert_eq!(req["method"], "terminal.get");
                        let mut info = live();
                        if i == 2 {
                            info["state"] = json!("finished");
                            info["exit_code"] = json!(17);
                            if change {
                                info["created_ms"] = json!(124);
                            }
                        }
                        info
                    };
                    let reply = json!({"jsonrpc":"2.0","id":req["id"],"result":result});
                    server
                        .write_all(json_line(&reply).as_bytes())
                        .await
                        .unwrap();
                }
            };
            let (result, ()) = tokio::join!(read, respond);
            if change {
                assert!(result.is_err());
            } else {
                let (info, text) = result.unwrap();
                assert_eq!(text, "screen for t7");
                assert_eq!(session_from_terminal(&info).exit_code, Some(17));
            }
        }
    }

    #[tokio::test]
    async fn stale_or_relay_terminal_never_receives_an_action() {
        for (key, value) in [
            ("created_ms", json!(124)),
            ("state", json!("finished")),
            ("cwd", json!("C:/other")),
            ("address", json!("t8")),
            ("labels", json!({"panel":acp_transport::RELAY_PANEL})),
        ] {
            let client = HerdClient::default();
            let (conn, server) = super::super::tests::rpc_pair();
            let id = instance(&conn, &live(), &Value::Null).unwrap();
            let mut info = live();
            info[key] = value;
            let action = client.checked_action(
                &conn,
                &id,
                "terminal.interrupt",
                json!({"terminal":"t7"}),
                Duration::from_secs(1),
            );
            let mut server = BufReader::new(server);
            let respond = async {
                let mut line = String::new();
                server.read_line(&mut line).await.unwrap();
                let req: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(req["method"], "terminal.get");
                let reply = json!({"jsonrpc":"2.0","id":req["id"],"result":info});
                server
                    .write_all(json_line(&reply).as_bytes())
                    .await
                    .unwrap();
            };
            let (result, ()) = tokio::join!(action, respond);
            assert!(!result.unwrap_err().attempted);
            assert_eq!(client.next_id.load(Ordering::Relaxed), 3);
        }
    }

    #[tokio::test]
    async fn send_lost_reply_and_interrupt_use_only_the_verified_connection() {
        for method in ["terminal.send", "terminal.interrupt", "terminal.put"] {
            let client = HerdClient::default();
            let (conn, server) = super::super::tests::rpc_pair();
            let id = instance(&conn, &live(), &Value::Null).unwrap();
            let params = json!({"terminal":"t7","text":"once"});
            let action =
                client.checked_action(&conn, &id, method, params.clone(), Duration::from_secs(2));
            let respond = async move {
                let mut server = BufReader::new(server);
                for name in ["terminal.get", method] {
                    let mut line = String::new();
                    server.read_line(&mut line).await.unwrap();
                    let req: Value = serde_json::from_str(&line).unwrap();
                    assert_eq!(req["method"], name);
                    if name == method {
                        assert_eq!(req["params"], params);
                        if method == "terminal.send" {
                            return;
                        }
                    }
                    let result = if name == method {
                        json!({"ok":true})
                    } else {
                        live()
                    };
                    let reply = json!({"jsonrpc":"2.0","id":req["id"],"result":result});
                    server
                        .write_all(json_line(&reply).as_bytes())
                        .await
                        .unwrap();
                }
            };
            let (result, ()) = tokio::join!(action, respond);
            if method == "terminal.send" {
                assert!(result.unwrap_err().attempted);
            } else {
                assert_eq!(result.unwrap()["ok"], true);
            }
            assert_eq!(client.next_id.load(Ordering::Relaxed), 4);
            assert!(conn.pending.lock().unwrap().is_empty());
        }
    }
}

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

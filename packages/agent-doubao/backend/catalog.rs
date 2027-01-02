//! Model catalog fallback for Doubao CLI.
use astrism_adapter_runtime::{hide_console, inject_widened_path, CatalogModel, CatalogResult};
use serde_json::{json, Value};
use std::{process::Stdio, time::Duration};
use tokio::process::Command;

use super::adapter::resolve_launch;

pub(super) async fn load(cli_path: Option<&str>) -> Result<Value, String> {
    let mut command = Command::new(resolve_launch(cli_path)?);
    command
        .args(["model", "list", "--output-format", "json"])
        .stdin(Stdio::null())
        .kill_on_drop(true);
    hide_console(&mut command);
    inject_widened_path(&mut command);

    let output = tokio::time::timeout(Duration::from_secs(20), command.output())
        .await
        .map_err(|_| "豆包 CLI 模型列表查询超时（20 秒）".to_owned())?
        .map_err(|err| format!("无法运行豆包 CLI 模型列表查询：{err}"))?;
    if !output.status.success() {
        return Err(format!("豆包 CLI 模型列表查询失败（{}）", output.status));
    }
    parse_model_list_json(&String::from_utf8_lossy(&output.stdout))
        .ok_or_else(|| "豆包 CLI 未返回有效的模型列表".into())
}

fn parse_model_list_json(stdout: &str) -> Option<Value> {
    let response = stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|row| {
            row["type"] == "result"
                && row["is_error"].as_bool() != Some(true)
                && row["result"]["type"] == "model_list"
        })?;
    let rows = response["result"]["models"].as_array()?;
    let mut catalog = CatalogResult {
        source: "doubao model list".into(),
        ..Default::default()
    };
    let mut configured_model = None;
    let mut configured_thinking = None;
    for row in rows {
        let (Some(id), Some(name)) = (row["id"].as_str(), row["name"].as_str()) else {
            continue;
        };
        let is_default = row["is_default"].as_bool().unwrap_or(false);
        if is_default && configured_model.is_none() {
            configured_model = Some(id);
            configured_thinking = row["default_effort"].as_str();
        }
        let thinking = row["efforts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        catalog.models.push(CatalogModel {
            id: id.to_owned(),
            label: name.to_owned(),
            sub: if is_default { "默认 · doubao" } else { "doubao" }.into(),
            thinking,
        });
    }

    let empty = catalog.models.is_empty();
    let mut data = catalog.to_json();
    data["configured_model"] = json!(configured_model);
    data["configured_thinking"] = json!(configured_thinking);
    data["problem"] = json!(empty.then_some("empty"));
    data["warning"] = json!(empty.then_some("豆包 CLI 未返回可用模型"));
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_result_among_logs_with_default_model_and_effort() {
        let stdout = concat!(
            "[cli-chat] {\"message\":\"starting\"}\n",
            r#"{"type":"result","result":{"type":"unrelated"}}"#, "\n",
            r#"{"type":"result","subtype":"success","is_error":false,"result":{"type":"model_list","models":[{"id":"seed-2-2-preview","name":"豆包 2.2 Turbo","is_default":true,"efforts":["low","medium","high"],"default_effort":"high"},{"id":"another-model","name":"Another model","is_default":false,"efforts":["low"],"default_effort":"low"}]}}"#, "\n",
            "[cli-chat] {\"message\":\"finished\"}\n",
        );
        assert_eq!(parse_model_list_json(stdout).unwrap(), json!({
            "models": [
                {"id":"seed-2-2-preview", "label":"豆包 2.2 Turbo", "sub":"默认 · doubao", "thinking":["low","medium","high"]},
                {"id":"another-model", "label":"Another model", "sub":"doubao", "thinking":["low"]}
            ],
            "source": "doubao model list",
            "thinking_embedded": false,
            "configured_model": "seed-2-2-preview",
            "configured_thinking": "high",
            "problem": null,
            "warning": null
        }));
    }

    #[test]
    fn handles_missing_defaults_and_malformed_model_rows() {
        let parse_rows = |models: Value| {
            let response = json!({"type":"result", "result":{"type":"model_list", "models":models}});
            parse_model_list_json(&response.to_string()).unwrap()
        };
        let without_default = parse_rows(json!([
            {"name":"Missing ID"},
            {"id":"one", "name":"One", "efforts":["low", false]}
        ]));
        assert_eq!(without_default["models"], json!([
            {"id":"one", "label":"One", "sub":"doubao", "thinking":["low"]}
        ]));
        assert!(without_default["configured_model"].is_null());
        assert!(without_default["configured_thinking"].is_null());

        let without_effort = parse_rows(json!([{"id":"one", "name":"One", "is_default":true}]));
        assert_eq!(without_effort["configured_model"], "one");
        assert!(without_effort["configured_thinking"].is_null());
        assert_eq!(without_effort["models"][0]["thinking"], json!([]));

        let empty = parse_rows(json!([]));
        assert_eq!(empty["models"], json!([]));
        assert_eq!(empty["problem"], "empty");
    }

    #[test]
    fn rejects_missing_and_malformed_results() {
        for stdout in [
            "",
            "[cli-chat] {}\n{malformed",
            r#"{"type":"log","result":{"type":"model_list","models":[]}}"#,
            r#"{"type":"result","is_error":true,"result":{"type":"model_list","models":[]}}"#,
            r#"{"type":"result","result":{"type":"model_list"}}"#,
            r#"{"type":"result","result":{"type":"model_list","models":{}}}"#,
        ] {
            assert!(parse_model_list_json(stdout).is_none(), "{stdout}");
        }
    }
}

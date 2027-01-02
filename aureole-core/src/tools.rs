use serde_json::{json,Value};
pub fn command_definitions()->Vec<Value>{vec![
json!({"type":"function","function":{"name":"run_command","description":"在当前项目按程序名与参数数组执行本地命令，不经过 shell。命令是本机进程，工作目录不是安全沙箱。输出较长时会返回 output_id 与 next_offset，可用 read_command_output 继续分页获取。",
            "parameters":{"type":"object","properties":{"program":{"type":"string"},"args":{"type":"array","items":{"type":"string"}}},"required":["program","args"],"additionalProperties":false}}}),
        json!({"type":"function","function":{"name":"read_command_output","description":"分页继续读取当前会话 run_command 输出（stdout/stderr）。",
            "parameters":{"type":"object","properties":{"output_id":{"type":"string"},"stream":{"type":"string","enum":["stdout","stderr"]},"offset":{"type":"integer","minimum":0},"max_bytes":{"type":"integer","minimum":1}},"required":["output_id"],"additionalProperties":false}}})
]}

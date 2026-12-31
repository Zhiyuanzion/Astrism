use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use std::{process::Stdio, time::Duration};

async fn send(out: &mut tokio::process::ChildStdin, value: &Value) {
    out.write_all(format!("{}\n", value).as_bytes()).await.unwrap();
}

async fn read_request(stream: &mut tokio::net::TcpStream) -> Option<Value> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let mut size = 0;
    loop {
        line.clear();
        assert!(reader.read_line(&mut line).await.unwrap() > 0);
        if line == "\r\n" { break; }
        if let Some(length) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
            size = length.trim().parse().unwrap();
        }
    }
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes).await.unwrap();
    if size==0 {None} else {Some(serde_json::from_slice(&bytes).unwrap())}
}

async fn model_request(listener:&tokio::net::TcpListener) -> (tokio::net::TcpStream,Value) {
    loop {
        let (mut stream,_)=listener.accept().await.unwrap();
        if let Some(request)=read_request(&mut stream).await{return (stream,request);}
        let body=json!({"data":[{"id":"fixture","context_length":65536}]}).to_string();
        stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).as_bytes()).await.unwrap();
    }
}

async fn respond(stream: &mut tokio::net::TcpStream, delta: Value, finish: &str) {
    let body = format!("data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        json!({"model":"fixture","choices":[{"index":0,"delta":delta,"finish_reason":null}]}),
        json!({"model":"fixture","choices":[{"index":0,"delta":{},"finish_reason":finish}],
            "usage":{"prompt_tokens":10,"completion_tokens":2}}));
    stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).await.unwrap();
    stream.write_all(body.as_bytes()).await.unwrap();
}

#[tokio::test]
async fn executable_owns_requests_and_rounds_and_can_be_cancelled() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let dir = tempfile::TempDir::new().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let secret = "example-worker-secret-42";
        let cfg=json!({"disabled_plugins":["lumen","mirage"],"enabled_plugins":["spark","polarizer"],
            "spark":{"mode":"boost","agent_policies":{"native":true}},"gateway":{"providers":[
            {"id":"fixture","name":"Fixture","url":format!("http://{}",listener.local_addr().unwrap()),"models":"fixture","token":"test-token"}
        ]}});
        let config=dir.path().join("config.json");
        std::fs::write(&config, cfg.to_string()).unwrap();
        // This test process is the desktop-side IPC peer, not a model client.
        let (started,received)=tokio::sync::oneshot::channel();
        let (expected_context, expected_rx)=tokio::sync::oneshot::channel();
        let provider=tokio::spawn(async move {
            let (mut first,request)=model_request(&listener).await;
            assert_eq!(request["model"],"fixture");
            let wire = request["messages"].to_string();
            assert!(!wire.contains(secret));
            let start = wire.find("API_KEY=[ASTRISM_SECRET_").expect("masked prompt") + "API_KEY=".len();
            let tag = wire[start..].split_once(']').unwrap().0.to_owned() + "]";
            let first_messages = request["messages"].as_array().unwrap().clone();
            let tools = request["tools"].clone();
            respond(&mut first,json!({"reasoning_content":format!("before tool {tag}"),"tool_calls":[{"index":0,"id":"read-1","type":"function","function":{"name":"read_file","arguments":json!({"path":"fixture.txt","secret":tag}).to_string()}}]}),"tool_calls").await;
            drop(first);
            let (mut second,request)=model_request(&listener).await;
            let mut history = request["messages"].as_array().unwrap().clone();
            assert_eq!(request["tools"], tools);
            assert!(history.starts_with(&first_messages));
            assert_eq!(history[first_messages.len()]["reasoning_content"], format!("before tool {tag}"));
            assert_eq!(history[first_messages.len()]["tool_calls"][0]["id"], "read-1");
            assert_eq!(history[first_messages.len()+1]["tool_call_id"], "read-1");
            assert!(history[first_messages.len()+1].get("reasoning_content").is_none());
            assert!(request["messages"].to_string().contains("IPC fixture file"));
            assert!(!request["messages"].to_string().contains(secret));
            assert!(request["messages"].to_string().contains(&tag));
            let answer = json!({"role":"assistant","content":format!("worker completed {tag}"),"reasoning_content":"after tool\n"});
            history.push(answer.clone());
            let actual: Value = serde_json::from_str(&json!(history).to_string().replace(&tag,secret)).unwrap();
            expected_context.send(json!({"messages":actual,"tools":request["tools"]})).unwrap();
            respond(&mut second,answer,"stop").await;
            drop(second);
            let (mut third,request)=model_request(&listener).await;
            assert_eq!(request["model"],"fixture");
            assert_eq!(request["tools"], tools);
            let continued = request["messages"].as_array().unwrap();
            assert!(continued.starts_with(&history));
            assert_eq!(continued.len(), history.len()+1);
            assert_eq!(continued.last().unwrap()["content"], "continue");
            assert!(!request["messages"].to_string().contains(secret));
            assert!(request["messages"].to_string().contains(&tag));
            started.send(()).unwrap();
            // Hold a third model request open; parent can terminate the worker.
            let mut data=[0u8;1];
            assert!(matches!(third.read(&mut data).await, Ok(0)|Err(_)));
        });
        let mut turn=json!({"config":config,"session":{"id":"chat-native-test","agent":"native","cwd":dir.path(),"title":"test","created_ms":0,"updated_ms":0},
            "prompt":format!("Read fixture.txt. API_KEY={secret}"),"model":"provider/fixture/fixture","thinking":null,
            "mode":null,"collaboration_mode":"default","goal":""});
        let mut child=Command::new(env!("CARGO_BIN_EXE_aureole")).arg("--worker")
            .stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true).spawn().unwrap();
        let mut input=child.stdin.take().unwrap();
        let mut lines=BufReader::new(child.stdout.take().unwrap()).lines();
        send(&mut input,&turn).await;
        let (mut tool,mut delta,mut trace,mut spark)=(false,false,false,false);
        let mut expected_rx=Some(expected_rx);
        loop {
            let msg:Value=serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            match msg["kind"].as_str().unwrap() {
                "call" => {
                    let reply=match msg["method"].as_str().unwrap() {
                        "sync"=>json!({"config":cfg,"notes":[]}),
                        "config"=>cfg.clone(),
                        "finish"=>json!(true),
                        "notes_pending"=>json!(false),
                        "tool"=>{assert_eq!(msg["args"]["name"],"read_file");assert_eq!(msg["args"]["args"]["secret"],secret);tool=true;json!("IPC fixture file")},
                        method=>panic!("Unexpected call {method}"),
                    };
                    send(&mut input,&json!({"Ok":reply})).await;
                }
                "event"=>{if msg["payload"]["content"]==format!("worker completed {secret}") {delta=true;}},
                "trace"=>trace=true,
                "prefix"=>turn["previous"]=msg["prefix"].clone(),
                "spark_context"=>{
                    let expected=expected_rx.take().unwrap().await.unwrap();
                    assert_eq!(msg["context"]["model"],"provider/fixture/fixture");
                    assert_eq!(msg["context"]["messages"],expected["messages"]);
                    assert_eq!(msg["context"]["tools"],expected["tools"]);
                    spark=true;
                },
                "done"=>{assert_eq!(msg["result"]["Ok"]["reply"],format!("worker completed {secret}"));break;},
                other=>panic!("Unexpected message {other}"),
            }
        }
        assert!(tool && delta && trace && spark);
        assert!(child.wait().await.unwrap().success());
        assert!(turn["previous"].is_object());
        let transcript = std::fs::read_to_string(dir.path().join("native_sessions/chat-native-test.json")).unwrap();
        assert!(!transcript.contains("before tool") && !transcript.contains("after tool"));
        turn["prompt"] = json!("continue");
        let mut child=Command::new(env!("CARGO_BIN_EXE_aureole")).arg("--worker")
            .stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true).spawn().unwrap();
        let mut input=child.stdin.take().unwrap();
        let mut lines=BufReader::new(child.stdout.take().unwrap()).lines();
        send(&mut input,&turn).await;
        loop {
            let msg:Value=serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            if msg["kind"]=="call" {
                assert_eq!(msg["method"],"sync");
                send(&mut input,&json!({"Ok":{"config":cfg,"notes":[]}})).await;
                break;
            }
        }
        // Wait for the third provider connection before killing so the fixture
        // verifies an actual in-flight network request is cancelled.
        while let Some(line)=lines.next_line().await.unwrap() {
            let msg:Value=serde_json::from_str(&line).unwrap();
            if msg["kind"]=="trace" {break;}
        }
        received.await.unwrap();
        child.kill().await.unwrap();
        let _=child.wait().await.unwrap();
        provider.await.unwrap();
    }).await.unwrap();
}

#[tokio::test]
async fn mirage_prefix_is_frozen_and_recall_is_appended() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let dir = tempfile::TempDir::new().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cfg = json!({"disabled_plugins":["lumen","spark","polarizer"],
            "mirage":{"apply_agents":{"native":true}},
            "gateway":{"providers":[{"id":"fixture","name":"Fixture",
                "url":format!("http://{}",listener.local_addr().unwrap()),"models":"fixture","token":"test-token"}]}});
        let config = dir.path().join("config.json");
        let memory = dir.path().join("mirage.json");
        std::fs::write(&config, cfg.to_string()).unwrap();
        std::fs::write(&memory, json!({"summary_md":"initial memory index"}).to_string()).unwrap();
        let recalled = json!({"ok":true,"count":1,"hits":[{"item":{"content":"newly recalled detail"}}]}).to_string();
        let provider = tokio::spawn(async move {
            let (mut stream, first) = model_request(&listener).await;
            let prefix = |request: &Value| request["messages"].as_array().unwrap().iter()
                .take_while(|m| m["role"] == "system").cloned().collect::<Vec<_>>();
            let fixed = prefix(&first);
            assert!(json!(fixed).to_string().contains("initial memory index"));
            assert!(first["tools"].as_array().unwrap().iter().any(|t| t["function"]["name"] == "mirage_search"));
            respond(&mut stream, json!({"content":"hello"}), "stop").await;
            drop(stream);
            let (mut stream, second) = model_request(&listener).await;
            assert_eq!(prefix(&second), fixed);
            assert!(!second["messages"].to_string().contains("updated memory index"));
            respond(&mut stream, json!({"tool_calls":[{"index":0,"id":"recall-1","type":"function",
                "function":{"name":"mirage_search","arguments":"{\"query\":\"detail\"}"}}]}), "tool_calls").await;
            drop(stream);
            let (mut stream, third) = model_request(&listener).await;
            assert_eq!(prefix(&third), fixed);
            assert_eq!(third["messages"].as_array().unwrap().last().unwrap()["role"], "tool");
            assert!(third["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().contains("newly recalled detail"));
            respond(&mut stream, json!({"content":"found it"}), "stop").await;
            drop(stream);
            let (mut stream, fourth) = model_request(&listener).await;
            assert_eq!(prefix(&fourth), fixed);
            assert!(fourth["messages"].to_string().contains("newly recalled detail"));
            respond(&mut stream, json!({"content":"remembered"}), "stop").await;
        });
        for (i, prompt) in ["hello", "find the detail", "continue"].iter().enumerate() {
            if i == 1 {
                std::fs::write(&memory, json!({"summary_md":"updated memory index"}).to_string()).unwrap();
            }
            let turn = json!({"config":config,"session":{"id":"chat-native-mirage","agent":"native","cwd":dir.path(),
                "title":"test","created_ms":0,"updated_ms":0},"prompt":prompt,"model":"provider/fixture/fixture",
                "thinking":null,"mode":null,"collaboration_mode":"default","goal":""});
            let mut child = Command::new(env!("CARGO_BIN_EXE_aureole")).arg("--worker")
                .stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true).spawn().unwrap();
            let mut input = child.stdin.take().unwrap();
            let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
            send(&mut input, &turn).await;
            loop {
                let msg: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                match msg["kind"].as_str().unwrap() {
                    "call" => {
                        let reply = match msg["method"].as_str().unwrap() {
                            "sync" => json!({"config":cfg,"notes":[]}),
                            "config" => cfg.clone(),
                            "finish" => json!(true),
                            "notes_pending" => json!(false),
                            "tool" => {
                                assert_eq!(i, 1);
                                assert_eq!(msg["args"]["name"], "mirage_search");
                                json!(recalled)
                            },
                            method => panic!("Unexpected call {method}"),
                        };
                        send(&mut input, &json!({"Ok":reply})).await;
                    }
                    "event" | "trace" => {},
                    "done" => {
                        assert!(msg["result"]["Ok"]["reply"].is_string(), "{msg}");
                        break;
                    }
                    other => panic!("Unexpected message {other}"),
                }
            }
            assert!(child.wait().await.unwrap().success());
        }
        provider.await.unwrap();
    }).await.unwrap();
}

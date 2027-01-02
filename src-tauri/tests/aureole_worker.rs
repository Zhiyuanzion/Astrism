#![cfg(feature = "host-fixture")]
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

// Test the installed runtime plugin, not a feature compiled into Aureole.
// Spark is built from this repository. Polarizer is a separate optional market package.
// CI supplies its released directory in the test dist; standalone tests can also use a local package artifact or fetch the release manifest.
async fn install_plugins(config:&std::path::Path)->(std::sync::Arc<astrism_plugin_host::Registration>,std::sync::Arc<std::sync::Mutex<Option<Value>>>){
    use astrism_plugin_host::{fetch_manifest, Registration, Registry, Store};
    let root = config.parent().unwrap();
    let dist = if let Some(dist) = std::env::var_os("ASTRISM_TEST_PLUGIN_DIST") {
        std::path::PathBuf::from(dist)
    } else {
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let dist = root.join("dist");
        let target = std::env::var_os("CARGO_TARGET_DIR").map(std::path::PathBuf::from)
            .unwrap_or_else(|| repo.join("src-tauri/target")).join("runtime-fixtures");
        let status = Command::new("node").current_dir(repo).arg("tools/package-runtime.mjs")
            .args(["--only","spark","--debug","--out"]).arg(&dist)
            .arg("--target-dir").arg(target).status().await.unwrap();
        assert!(status.success(),"Runtime package build failed");
        dist
    };
    let store=Store{root:root.join("plugins"),dist};
    let registry=Registry::default();
    let sampled=std::sync::Arc::new(std::sync::Mutex::new(None));
    let client=reqwest::Client::new();
    for package in ["polarizer","spark"]{
        let manifest=store.dist.join(format!("plugins/packages/{package}.json"));
        let src=match std::fs::read_to_string(&manifest) {
            Ok(source)=>source,
            Err(e) if package=="polarizer" && e.kind()==std::io::ErrorKind::NotFound => {
                let market_manifest="market/packages/polarizer/package.hub.json";
                let url=if store.dist.join(market_manifest).is_file() {
                    format!("astrism-dist:{market_manifest}")
                } else {
                    "https://raw.githubusercontent.com/Zhiyuanzion/Astrism-Plugins/b8d9e09067ce0431c28b0dd87c9b12e5df2557ff/packages/polarizer/package.hub.json".to_owned()
                };
                fetch_manifest(&client,&store.dist,&url).await.expect("Fetch optional Polarizer market package")
            }
            Err(e)=>panic!("Read test package {}: {e}",manifest.display()),
        };
        let sample=sampled.clone();
        store.install_checked(&client,&src,Some(true),&registry,|item|
            Registration::new(item,&store.root,json!({"mode":"boost","agent_native":true}),config.to_owned(),false,
                std::sync::Arc::new(move |_,_,method,p,_| {let sample=sample.clone();Box::pin(async move{
                    if method!="model.chat"{return Err(format!("Unexpected callback {method}"));}
                    *sample.lock().unwrap()=Some(p);Ok(json!({"content":"{\"prediction\":\"继续\"}","prompt_tokens":100,"cached_tokens":90}))
                })}))
        ).await.unwrap();
    }
    (registry.service("request.snapshot").unwrap(),sampled)
}

#[tokio::test]
async fn executable_owns_requests_and_rounds_and_can_be_cancelled() {
    let dir = tempfile::TempDir::new().unwrap();
    let (snapshot,sampled)=install_plugins(&dir.path().join("config.json")).await;
    tokio::time::timeout(Duration::from_secs(60), async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let secret = "example-worker-secret-42";
        let cfg=json!({"disabled_plugins":["lumen","mirage"],"gateway":{"providers":[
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
        let capture=snapshot.call("service",json!({"service":"request.snapshot","params":{"op":"begin","session_id":"chat-native-test","agent":"native"}})).await.unwrap();
        assert_eq!(capture,true);
        let mut turn=json!({"capture_request":capture,"config":config,"session":{"id":"chat-native-test","agent":"native","cwd":dir.path(),"title":"test","created_ms":0,"updated_ms":0},
            "prompt":format!("Read fixture.txt. API_KEY={secret}"),"model":"provider/fixture/fixture","thinking":null,
            "mode":null,"collaboration_mode":"default","goal":"","policy":"Normal"});
        let mut child=Command::new(env!("CARGO_BIN_EXE_aureole-host-fixture")).arg("--worker")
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
                "request_snapshot"=>{
                    let expected=expected_rx.take().unwrap().await.unwrap();
                    assert_eq!(msg["context"]["model"],"provider/fixture/fixture");
                    assert_eq!(msg["context"]["messages"],expected["messages"]);
                    assert_eq!(msg["context"]["tools"],expected["tools"]);
                    snapshot.call("service",json!({"service":"request.snapshot","params":{"op":"complete","session_id":"chat-native-test","agent":"native","context":msg["context"]}})).await.unwrap();
                    let prediction=snapshot.call("command",json!({"command":"predict","params":{"session_id":"chat-native-test","agent":"native"}})).await.unwrap();
                    assert_eq!(prediction["prediction"],"继续");assert_eq!(prediction["cached_tokens"],90);
                    let request=sampled.lock().unwrap().take().unwrap();
                    let messages=request["messages"].as_array().unwrap();
                    assert_eq!(&messages[..messages.len()-1],expected["messages"].as_array().unwrap());
                    assert_eq!(messages.last().unwrap()["role"],"user");
                    assert_eq!(request["tools"],expected["tools"]);assert_eq!(request["model"],msg["context"]["model"]);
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
        let mut child=Command::new(env!("CARGO_BIN_EXE_aureole-host-fixture")).arg("--worker")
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

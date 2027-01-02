use serde_json::{json,Value};
use std::{io::{Read,Write},process::{Command,Stdio}};
#[test]
fn standalone_turn_edits_file_without_astrism() {
    let dir=tempfile::tempdir().unwrap();
    let root=dir.path().join("project");std::fs::create_dir_all(&root).unwrap();
    let config=dir.path().join("config.json");
    let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint=format!("http://{}/v1",listener.local_addr().unwrap());
    std::fs::write(&config,json!({"base_url":endpoint,"model":"fixture-model","permission":"auto"}).to_string()).unwrap();
    let server=std::thread::spawn(move||{
        let mut rounds=0;
        while rounds<2 {
            let (mut conn,_)=listener.accept().unwrap();
            conn.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
            let mut raw=Vec::new();
            let mut buf=[0u8;4096];
            let header_end=loop {
                let n=conn.read(&mut buf).unwrap();
                assert!(n>0);raw.extend_from_slice(&buf[..n]);
                if let Some(i)=raw.windows(4).position(|w|w==b"\r\n\r\n"){
                    let header=String::from_utf8_lossy(&raw[..i]);
                    let len=header.lines().find_map(|line|line.to_lowercase().strip_prefix("content-length:").and_then(|s|s.trim().parse::<usize>().ok())).unwrap_or(0);
                    if raw.len()>=i+4+len{break i+4}
                }
            };
            let (mime,body)=if raw.starts_with(b"GET ") {
                ("application/json",json!({"data":[{"id":"fixture-model","context_length":32000}]}).to_string())
            }else{
                let request:Value=serde_json::from_slice(&raw[header_end..]).unwrap();
                rounds+=1;
                let event=if rounds==1 {
                    assert!(request["tools"].as_array().unwrap().iter().any(|d|d["function"]["name"]=="write_file"));
                    json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call-write","function":{"name":"write_file","arguments":json!({"path":"hello.txt","mode":"create","content":"Aureole independent\n"}).to_string()}}]},"finish_reason":"tool_calls"}]})
                }else{
                    let last=request["messages"].as_array().unwrap().last().unwrap();
                    assert_eq!(last["role"],"tool");
                    let result:Value=serde_json::from_str(last["content"].as_str().unwrap()).unwrap();
                    assert_eq!(result["ok"],true);
                    json!({"choices":[{"delta":{"content":"File written."},"finish_reason":"stop"}]})
                };
                ("text/event-stream",format!("data: {event}\n\ndata: [DONE]\n\n"))
            };
            write!(conn,"HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
    });
    let mut child=Command::new(env!("CARGO_BIN_EXE_aureole")).args(["--plain","-C",root.to_str().unwrap(),"--config",config.to_str().unwrap(),"--permission","auto","--model","fixture-model"])
        .env_remove("AUREOLE_BASE_URL").env_remove("AUREOLE_MODEL").env_remove("AUREOLE_API_KEY").env_remove("AUREOLE_PROTOCOL").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"Create hello.txt\n/exit\n").unwrap();
    let output=child.wait_with_output().unwrap();assert!(output.status.success(),"{:?}",output);
    server.join().unwrap();
    assert_eq!(std::fs::read_to_string(root.join("hello.txt")).unwrap(),"Aureole independent\n");
    assert!(String::from_utf8_lossy(&output.stdout).contains("File written."));
    let history=std::fs::read_dir(dir.path().join("native_sessions")).unwrap().flatten().find(|f|f.path().extension().is_some_and(|s|s=="json")&&!f.file_name().to_string_lossy().ends_with(".interaction.json")).unwrap();
    let turns:Value=serde_json::from_slice(&std::fs::read(history.path()).unwrap()).unwrap();
    assert_eq!(turns[0]["blocks"][0]["text"],"Create hello.txt");
}

use aureole_core::{command, hashline, model};
use serde_json::{json, Value};
use std::io::{Read, Write};

#[tokio::test]
async fn local_tools_edit_and_run_in_real_workspace() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let cwd = root.to_str().unwrap();
    let path = "hello.txt";
    let create = json!({"path":path,"mode":"create","content":"hello\nworld\n"});
    hashline::commit(cwd, &create, hashline::prepare(cwd,&create).unwrap(), None).unwrap();
    let read: Value = serde_json::from_str(&hashline::read(cwd,json!({"path":path})).unwrap()).unwrap();
    let anchor = read["content"].as_str().unwrap().lines().next().unwrap().split_once('|').unwrap().0;
    let edit = json!({"path":path,"mode":"edit","revision":read["revision"],"edits":[{"op":"replace","start":anchor,"lines":["Aureole"]}]});
    hashline::commit(cwd,&edit,hashline::prepare(cwd,&edit).unwrap(),None).unwrap();
    assert_eq!(std::fs::read_to_string(root.join(path)).unwrap(),"Aureole\nworld\n");
    let output=if cfg!(windows) {
        command::command("chat-test",cwd,&json!({"program":"cmd.exe","args":["/c","type","hello.txt"]})).await.unwrap()
    } else {
        command::command("chat-test",cwd,&json!({"program":"cat","args":["hello.txt"]})).await.unwrap()
    };
    assert_eq!(output["exit_code"],0);
    assert!(output["stdout"].as_str().unwrap().contains("Aureole"));
}

struct Sink(std::sync::Mutex<String>);
impl model::DeltaSink for Sink {
    fn emit<'a>(&'a self,delta:&'a str,_:&'a str)->futures_util::future::BoxFuture<'a,()>{
        Box::pin(async move{self.0.lock().unwrap().push_str(delta);})
    }
    fn require_complete(&self)->bool{true}
}

#[tokio::test]
async fn real_http_stream_returns_text_tool_and_usage() {
    let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address=listener.local_addr().unwrap();
    let server=std::thread::spawn(move||{
        let (mut connection,_)=listener.accept().unwrap();
        let mut request=Vec::new();
        let mut buf=[0u8;4096];
        loop {
            let n=connection.read(&mut buf).unwrap();
            if n==0{break}
            request.extend_from_slice(&buf[..n]);
            if let Some(end)=request.windows(4).position(|w|w==b"\r\n\r\n"){
                let header=String::from_utf8_lossy(&request[..end]);
                let length=header.lines().find_map(|line|line.to_lowercase().strip_prefix("content-length:").and_then(|n|n.trim().parse::<usize>().ok())).unwrap_or_default();
                if request.len()>=end+4+length{break}
            }
        }
        let raw=String::from_utf8_lossy(&request);
        assert!(raw.contains("POST /v1/chat/completions"));
        assert!(raw.contains("fixture-model"));
        let body=concat!(
            "data: {\"model\":\"fixture-model\",\"choices\":[{\"delta\":{\"content\":\"hello\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call-1\",\"function\":{\"name\":\"read_file\",\"arguments\":\"{}\"}}]},\"finish_reason\":\"tool_calls\"}],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":3}}\n\n",
            "data: [DONE]\n\n");
        write!(connection,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
    });
    let endpoint=model::Endpoint{base_url:format!("http://{address}/v1"),token:String::new(),direct:true,protocol:model::Protocol::Openai,models:String::new(),id:"direct".into(),name:"Fixture".into()};
    let sink=Sink(std::sync::Mutex::new(String::new()));
    let (turn,_)=model::stream_chat_with_tools_metered(&model::http_client(),&endpoint,"fixture-model",None,vec![json!({"role":"user","content":"hello"})],Some(&[hashline::read_definition()]),Some(5),&sink).await.unwrap();
    server.join().unwrap();
    assert_eq!(&*sink.0.lock().unwrap(),"hello");
    assert_eq!(turn.tool_calls[0].name,"read_file");
    assert_eq!(turn.prompt_tokens,Some(12));
}

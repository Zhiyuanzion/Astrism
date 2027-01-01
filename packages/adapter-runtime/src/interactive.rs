//! JSON portion of an interactive CLI. The desktop owns the CLI pipes, runs
//! hooks and approves requests. Providers retain only their parsing state.
use crate::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{LazyLock,Mutex};
use std::time::{Duration,Instant};
use tokio::{io::{AsyncWrite,AsyncWriteExt},process::Command};

pub trait Protocol: Send {
    fn native_id(&self)->&str;
    fn steer(&self, _text:&str, _id:u64)->Result<SteerAction,String>{
        Err("当前代理不支持插话".into())
    }
    fn receive(&mut self,turn:&mut Turn<'_>,event:&Value)->Result<Option<Value>,String>;
}

pub struct Turn<'a>{
    pub session:&'a AgentChatSession,
    pub declined:bool,
    pub outbox:Vec<Value>,
    effects:Vec<Effect>,
    started:Instant,
}

impl Turn<'_>{
    pub fn request(&mut self,request:Request)->Result<(),String>{
        self.effects.push(Effect::Approval(request));Ok(())
    }
    pub fn log(&mut self,kind:&str,content:&str,raw:Value){
        self.effects.push(Effect::Log{kind:kind.into(),content:content.into(),raw})
    }
    pub fn cancel(&mut self,id:&Value){self.effects.push(Effect::Cancel(id.clone()));}
    pub fn finish(&self,reply:&str,thread:&str,model:&Value,effort:&Value,tokens:&Value,cost:&Value)->Reply{
        if reply.trim().is_empty(){return Err("代理结束了本轮，但未返回回复。".into());}
        let ms=self.started.elapsed().as_millis().max(1) as u64;
        Ok(json!({"reply":reply,"mode":"json-stream","agent_session_id":thread,"actual_model":model,"actual_thinking":effort,
            "duration_ms":ms,"tokens_out":tokens,"cost_usd":cost,"tok_per_sec":tokens.as_f64().map(|n|n*1000.0/ms as f64)}))
    }
}

pub fn resume_id(session:&AgentChatSession)->Option<&str>{
    session.agent_session_id.as_deref().map(str::trim).filter(|s|!s.is_empty() && !s.starts_with("hub-"))
}

struct Active{
    protocol:Box<dyn Protocol>,
    session:AgentChatSession,
    started:Instant,
}
static ACTIVE:LazyLock<Mutex<HashMap<u64,Active>>>=LazyLock::new(Mutex::default);

pub fn begin(p:&Value, protocol:impl Protocol+'static,command:&Command,first:Value)->Reply {
    let id=decode(&p["handle"])?;
    let session=decode(&p["session"])?;
    let cmd=command.as_std();
    let args:Vec<_>=cmd.get_args().map(|x|x.to_string_lossy()).collect();
    let env:HashMap<_,_>=cmd.get_envs().filter_map(|(k,v)|Some((k.to_string_lossy(),v?.to_string_lossy()))).collect();
    let mut active=ACTIVE.lock().map_err(|e|e.to_string())?;
    if active.contains_key(&id){return Err("Agent turn already active".into());}
    active.insert(id,Active{protocol:Box::new(protocol),session,started:Instant::now()});
    Ok(json!({"args":args,"env":env,"first":first}))
}

pub fn handle(method:&str,p:&Value)->Reply {
    let handle=decode::<u64>(&p["handle"])?;
    let mut active=ACTIVE.lock().map_err(|e|e.to_string())?;
    if method=="agent.close" {active.remove(&handle);return Ok(Value::Null);}
    let state=active.get_mut(&handle).ok_or("Agent turn no longer active")?;
    match method{
        "agent.steer"=>Ok(json!(state.protocol.steer(text(p,"text")?,decode(&p["id"])?)?)),
        "agent.receive"=>{
            let mut turn=Turn{session:&state.session,declined:p["declined"]==true,started:state.started,outbox:vec![],effects:vec![]};
            let result=state.protocol.receive(&mut turn,&p["packet"])?;
            Ok(json!({"nativeId":state.protocol.native_id(),"outbox":turn.outbox,"effects":turn.effects,"result":result}))
        }
        _=>Err(format!("Unknown interactive method {method}"))
    }
}

pub async fn send(writer:&mut(impl AsyncWrite+Unpin),packet:&Value)->Result<(),String>{
    let mut data=serde_json::to_vec(packet).map_err(|e|e.to_string())?;
    data.push(b'\n');
    tokio::time::timeout(Duration::from_secs(30),async{
        writer.write_all(&data).await?;
        writer.flush().await
    }).await.map_err(|_|"代理写入超时")?.map_err(|e|format!("代理连接已断开：{e}"))
}

/// Native executable selection for catalog probes, prediction and fork requests.
pub fn native_command(a:&impl AgentAdapter,configured:Option<&str>)->Result<Command,String>{
    let key=a.key();
    let path=configured.map(str::trim).filter(|s|!s.is_empty()).map(str::to_owned)
        .or_else(||find_agent_executable(key)).ok_or_else(||format!("找不到 {key} 可执行文件"))?;
    let bin=PathBuf::from(path);
    #[cfg(windows)]
    let (bin,script)=if bin.extension().is_some_and(|ext|ext.eq_ignore_ascii_case("exe")) {
        (bin,None)
    } else {
        let modules=bin.parent().ok_or("找不到代理安装目录")?.join("node_modules");
        a.windows_native_program(bin,&modules)?
    };
    #[cfg(not(windows))]
    let script:Option<PathBuf>=None;
    let mut cmd=if let Some(script)=script{
        let mut cmd=Command::new("node");cmd.arg(script);cmd
    }else{
        if !bin.is_absolute()||!bin.is_file(){return Err(format!("未找到可用的 {key} 原生程序。"));}
        Command::new(bin)
    };
    use std::process::Stdio;
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    inject_widened_path(&mut cmd);
    hide_console(&mut cmd);
    Ok(cmd)
}

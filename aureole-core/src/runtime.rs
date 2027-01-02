//! Standalone local turn execution using the original Aureole tool, model and
//! transcript implementations. Desktop-only integrations are supplied by the host.
use crate::{command,conversation as conv,hashline,lsp,model,questions,skills,source_tools,transcript as ts};
use futures_util::future::BoxFuture;
use serde_json::{json,Value};
use std::path::Path;

pub struct Turn<'a> {
    pub config: &'a Path,
    pub sid: &'a str,
    pub cwd: &'a str,
    pub prompt: &'a str,
    pub system_prompt: Option<&'a str>,
    pub model: &'a str,
    pub thinking: Option<&'a str>,
    pub permission: &'a str,
    pub collaboration_mode: &'a str,
    pub goal: &'a str,
    pub lsp_servers: &'a str,
}
/// Frontends supply the existing interactive approval/question UI.
pub trait Io: model::DeltaSink {
    fn confirm<'a>(&'a self,name:&'a str,detail:&'a str)->BoxFuture<'a,Result<bool,String>>;
    fn ask<'a>(&'a self,args:&'a Value)->BoxFuture<'a,Result<String,String>>;
    fn tool_started(&self,_name:&str){}
    fn tool_finished(&self,_name:&str,_result:&str,_error:bool){}
    fn plan(&self,_plan:&Value){}
}
fn local_skills() -> Vec<&'static skills::BuiltinSkill> {
    skills::AUREOLE_SKILLS.iter().filter(|s| !matches!(s.id,"galaxia-collaboration"|"iris-visualization")).collect()
}
pub fn definitions(cwd:&str, lsp_servers:&str, readonly:bool)->Vec<Value>{
    let mut defs=vec![hashline::read_definition(),hashline::write_definition(),
        source_tools::list_directory_definition(),source_tools::search_files_definition(),source_tools::git_inspect_definition(),
        questions::definition(),conv::plan_definition(),conv::history_definition()];
    defs.extend(crate::tools::command_definitions());
    if lsp::available(lsp_servers,cwd){defs.push(lsp::definition());}
    let skills=local_skills();
    let descriptions=skills.iter().map(|s|format!("{}: {}",s.id,s.description())).collect::<Vec<_>>().join("; ");
    defs.push(json!({"type":"function","function":{"name":"read_skill","description":format!("按需阅读一个内置技能的指导全文。可用技能：{descriptions}"),"parameters":{"type":"object","properties":{"name":{"type":"string","enum":skills.iter().map(|s|s.id).collect::<Vec<_>>()}},"required":["name"],"additionalProperties":false}}}));
    if readonly {defs.retain(|d| !matches!(d["function"]["name"].as_str(),Some("write_file"|"run_command")));}
    defs
}
fn command_detail(args:&Value)->String{
    let prog=args["program"].as_str().unwrap_or_default();
    let argv=args["args"].as_array().map(|a|a.iter().map(|v|v.as_str().unwrap_or_default()).collect::<Vec<_>>().join(" ")).unwrap_or_default();
    format!("$ {prog} {argv}")
}
async fn execute<I:Io>(turn:&Turn<'_>,history:&[ts::Turn],defs:&[Value],name:&str,mut args:Value,io:&I)->Result<String,String>{
    let allowed=defs.iter().any(|d|d["function"]["name"]==name);
    if !allowed{return Err("工具未启用".into())}
    if !args.is_object(){return Err("工具参数必须为 JSON 对象".into())}
    match name {
        "read_file"=>{let cwd=turn.cwd.to_string();tokio::task::spawn_blocking(move||hashline::read(&cwd,args)).await.map_err(|e|e.to_string())?},
        "write_file"=>{
            let cwd=turn.cwd.to_owned();let params=args.clone();
            let p=tokio::task::spawn_blocking(move||hashline::prepare(&cwd,&params)).await.map_err(|e|e.to_string())??;
            if !matches!(turn.permission,"auto"|"yolo"|"acceptEdits") && !io.confirm(name,&p.detail).await?{return Err("用户拒绝执行".into())}
            let result=hashline::commit(turn.cwd,&args,p,None)?;
            Ok(conv::compact(result))
        }
        "run_command"=>{
            if !matches!(turn.permission,"auto"|"yolo") && !io.confirm(name,&command_detail(&args)).await?{return Err("用户拒绝执行".into())}
            command::command(turn.sid,turn.cwd,&args).await.map(conv::compact)
        }
        "read_command_output"=>command::read_command_output(turn.sid,&args).map(conv::compact),
        "list_directory"|"search_files"|"git_inspect"=>{
            let raw=args["path"].as_str().filter(|s|!s.is_empty()).unwrap_or(turn.cwd);
            let path=command::target_path(turn.cwd,raw)?;
            args["path"]=json!(path.to_string_lossy());
            let (result,_)=match name {
                "list_directory"=>source_tools::exec_list_directory(&args).await?,
                "search_files"=>source_tools::exec_search_files(&args).await?,
                _=>source_tools::exec_git_inspect(&args).await?,
            };
            Ok(result)
        }
        "lsp_query"=>lsp::query(turn.cwd,turn.lsp_servers,args).await.map(conv::compact),
        "update_plan"=>{let p=conv::validated_plan(&args)?;io.plan(&p);Ok(conv::compact(p))},
        "request_user_input"=>io.ask(&args).await,
        "read_context_history"=>conv::read_history(history,&args).map(conv::compact),
        "read_skill"=>{let id=args["name"].as_str().ok_or("缺少技能名称")?;let skill=local_skills().into_iter().find(|s|s.id==id).ok_or("未找到内置技能")?;Ok(conv::compact(json!({"name":skill.id,"content":skill.content})))}
        _=>Err("未知工具".into()),
    }
}
pub async fn run_turn<I:Io>(http:&reqwest::Client,endpoint:&model::Endpoint,turn:Turn<'_>,io:&I)->Result<String,String>{
    command::ensure_trusted_root(turn.cwd)?;
    let prompt_text=turn.prompt.trim();if prompt_text.is_empty(){return Err("消息不能为空".into())}
    let readonly=turn.permission=="readonly"||turn.collaboration_mode=="plan";
    let permission=if readonly{"readonly"}else{turn.permission};
    let mut turns=ts::load(turn.config,turn.sid)?;
    let mut writer=ts::TranscriptWriter::new(&turns);
    let window=model::ensure_context_window(http,endpoint,turn.model).await.unwrap_or(96_000);
    let mut messages=Vec::new();
    if let Some(text)=turn.system_prompt.filter(|s|!s.trim().is_empty()){
        messages.push(json!({"role":"system","content":text}));
    }
    // Factual runtime context, distinct from the user's editable prompt.
    messages.push(json!({"role":"system","content":json!({"cwd":turn.cwd,"os":std::env::consts::OS,"arch":std::env::consts::ARCH,"permission":permission,"collaboration_mode":turn.collaboration_mode,"goal":turn.goal}).to_string()}));
    messages.extend(conv::history_entries(&turns,window/4).into_iter().map(|(_,v)|v));
    let id=format!("{}-{}",turn.sid,crate::now_ms());
    messages.push(json!({"role":"user","content":prompt_text}));
    turns.push(ts::turn("user",id.clone(),vec![ts::text_block(prompt_text)]));
    turns.push(ts::turn("assistant",format!("{id}-assistant"),vec![]));
    writer.save(turn.config,turn.sid,&turns)?;
    let defs=definitions(turn.cwd,turn.lsp_servers,readonly);
    let mut text=String::new();let mut seq=0usize;
    let scoped=Turn{permission,..turn};
    loop {
        conv::compact_results(&mut messages,window/2);
        let (response,_)=model::stream_chat_with_tools_metered(http,endpoint,scoped.model,scoped.thinking,messages.clone(),Some(&defs),None,io).await?;
        if response.finish_reason.as_deref()==Some("length"){return Err("Aureole 模型输出被截断，请缩小任务范围或提高输出上限".into())}
        if response.tool_calls.is_empty()&&response.content.trim().is_empty(){return Err("Aureole 未收到模型正文或有效工具调用，请检查模型网关".into())}
        if !response.content.trim().is_empty(){
            turns.last_mut().unwrap().blocks.push(ts::text_block(&response.content));text.push_str(&response.content);text.push('\n');
            writer.save(scoped.config,scoped.sid,&turns)?;
        }
        messages.push(conv::assistant_message(&response));
        if response.tool_calls.is_empty(){return Ok(text.trim().into())}
        for tool in response.tool_calls {
            seq+=1;let call=format!("{id}-{seq}");let parsed=serde_json::from_str::<Value>(if tool.arguments.trim().is_empty(){"{}"}else{&tool.arguments}).map_err(|e|e.to_string());
            io.tool_started(&tool.name);
            let receipt=parsed.as_ref().ok().map(|args|json!({"path":args.get("path"),"program":args.get("program"),"scope":args.get("scope")}).to_string());
            turns.last_mut().unwrap().blocks.push(ts::tool_block("tool_use",&call,&tool.name,receipt,None,false));
            writer.save(scoped.config,scoped.sid,&turns)?;
            let result=match parsed{Ok(args)=>execute(&scoped,&turns,&defs,&tool.name,args,io).await,Err(e)=>Err(e)};
            let (result,error)=match result{Ok(r)=>{let failed=serde_json::from_str::<Value>(&r).ok().is_some_and(|v|v["ok"]==false);(r,failed)},Err(e)=>(json!({"error":e}).to_string(),true)};
            io.tool_finished(&tool.name,&result,error);
            turns.last_mut().unwrap().blocks.push(ts::tool_block("tool_result",&call,&tool.name,None,Some(if error{"工具未执行或执行失败（详情见本轮回复）".into()}else{"原生工具已执行（中间输出未持久化）".into()}),error));
            writer.save(scoped.config,scoped.sid,&turns)?;
            messages.push(json!({"role":"tool","tool_call_id":tool.id,"content":result}));
        }
    }
}

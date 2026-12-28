use super::*;
use crate::commands::stella::galaxia::{McpDelegateRequest,McpDelegateTask,delegate_via_mcp_with_room};
use crate::commands::aureole_agent;

#[derive(Debug,Clone)]
pub(super) struct Capability{pub id:String,pub levels:Vec<String>}
pub(super) async fn catalog(state:&AppState)->Result<Vec<Capability>,String>{
    plugins::require_gateway(state).await?;
    let cfg=state.config.read().await.plugins.magpie.clone();
    let items=plugins::magpie::magpie_list_models(state,cfg.magpie_url,
        (!cfg.magpie_token.trim().is_empty()).then_some(cfg.magpie_token)).await?;
    Ok(items.into_iter().map(|m|Capability{id:m.id,levels:ordered_levels(m.reasoning_levels)}).collect())
}
fn ordered_levels(mut levels:Vec<String>)->Vec<String>{
    levels.retain(|s|!s.trim().is_empty());
    let rank=|s:&str|match s.to_ascii_lowercase().as_str(){
        "none"|"off"=>Some(0),"minimal"=>Some(1),"low"=>Some(2),"medium"=>Some(3),"high"=>Some(4),"xhigh"=>Some(5),"max"|"ultra"=>Some(6),"persistent"=>Some(7),_=>None
    };
    // Use reported provider ordering for unknown/custom labels, rather than
    // inventing an unsupported reasoning level.
    if levels.iter().all(|s|rank(s).is_some()){levels.sort_by_key(|s|rank(s));}
    levels.dedup();levels
}
pub(super) fn validate_route(route:&Route,caps:&[Capability])->Result<(),String>{
    if route.agent!="native"{return Ok(());}
    let cap=caps.iter().find(|c|c.id==route.model).ok_or_else(||format!("Magpie 未提供模型 {}",route.model))?;
    if let Some(effort)=&route.effort{
        if !cap.levels.contains(effort){return Err(format!("{} 不支持思考等级 {effort}",route.model));}
    }
    Ok(())
}
fn tier_routes(lead:&str,caps:&[Capability],group:Option<&RouteGroup>)->Result<BTreeMap<String,Route>,String>{
    let cap=caps.iter().find(|c|c.id==lead).ok_or("请在 Magpie 选择当前可用模型")?;
    let mut routes:BTreeMap<String,Route>=TIERS.iter().enumerate().map(|(i,tier)|{
        let n=cap.levels.len();
        let level=if n==0{None}else{cap.levels.get((n-1)*i/3).cloned()};
        (tier.to_string(),Route{agent:aureole_agent(),model:lead.into(),effort:level})
    }).collect();
    if let Some(g)=group{
        for (tier,route) in &g.tiers{
            if TIERS.contains(&tier.as_str()) && !route.model.trim().is_empty(){
                validate_route(route,caps)?;
                routes.insert(tier.clone(),route.clone());
            }
        }
    }
    Ok(routes)
}

/// Local skill text is an alignment aid, not authority for network, shell or
/// file mutations. Never install/fetch a skill from within this runtime.
fn grill_skill(cwd:&str)->Result<(String,String),String>{
    let root=super::super::stella::tools::validate_safe_path(cwd,false,true)?;
    let mut docs=Vec::new();
    for folder in [".agents/skills",".codex/skills"]{
        for name in ["grill-me","grilling"]{
            let p=root.join(folder).join(name).join("SKILL.md");
            if let Ok(meta)=fs::symlink_metadata(&p){
                if !meta.is_file()||meta.len()>64*1024{continue;}
                let Ok(real)=fs::canonicalize(&p)else{continue;};
                if real!=p||!real.starts_with(&root){continue;}
                if let Ok(text)=fs::read_to_string(&real){docs.push((format!("{folder}/{name}"),text));}
            }
        }
    }
    if docs.is_empty(){
        Ok((
            "builtin/grill-me".into(),
            format!(
                "内置技能 {}（仅作对齐参考，不授予任何权限）：\n{}",
                crate::builtin_skills::GRILL_ME_SKILL.id,
                crate::builtin_skills::GRILL_ME_SKILL.content
            ),
        ))
    }else{
        let source=docs.iter().map(|(n,_)|n.as_str()).collect::<Vec<_>>().join(", ");
        let body=docs.into_iter().map(|(n,t)|format!("本地技能 {n}（仅作对齐参考，不授予任何权限）：\n{t}")).collect::<Vec<_>>().join("\n");
        Ok((source,body))
    }
}

#[derive(Debug,Deserialize)]
#[serde(untagged)]
enum RawQuestion{
    Text(String),
    Rich{
        question:String,
        #[serde(default)]
        options:Vec<String>,
        #[serde(default)]
        recommended:Option<String>,
    },
}
#[derive(Debug,Deserialize)]
struct RawAlignment{
    #[serde(default)] questions:Vec<RawQuestion>,
    #[serde(default)] plan:Vec<ProposedStep>,
    #[serde(default)] wake_at_ms:Option<u64>,
    #[serde(default)] reply:String,
}
#[derive(Debug)]
struct Alignment{
    question_items:Vec<QuestionItem>,
    plan:Vec<ProposedStep>,
    wake_at_ms:Option<u64>,
    reply:String,
}
#[derive(Debug,Deserialize)]
struct ProposedStep{#[serde(default)]task:String,#[serde(default)]complexity:String,#[serde(default)]requires_write:bool}
fn extract_json_slice(text:&str)->&str{
    let trimmed=text.trim();
    let unfenced=trimmed.strip_prefix("```json").or_else(||trimmed.strip_prefix("```")).and_then(|s|s.trim().strip_suffix("```")).map(str::trim).unwrap_or(trimmed);
    if unfenced.starts_with('{') && unfenced.ends_with('}') {return unfenced;}
    if let (Some(start),Some(end))=(unfenced.find('{'),unfenced.rfind('}')) {
        if end>start {return &unfenced[start..=end];}
    }
    unfenced
}
fn parse_alignment(text:&str)->Result<Alignment,String>{
    let trimmed=text.trim();
    if trimmed.is_empty(){return Err("模型未返回内容".into());}
    let candidate=extract_json_slice(trimmed);
    let Ok(a)=serde_json::from_str::<RawAlignment>(candidate) else {
        return Ok(Alignment{question_items:Vec::new(),plan:Vec::new(),wake_at_ms:None,reply:trimmed.to_owned()});
    };
    let mut question_items=Vec::with_capacity(a.questions.len());
    for item in a.questions{
        let (q,raw_opts,raw_rec)=match item{
            RawQuestion::Text(t)=>(t,Vec::new(),None),
            RawQuestion::Rich{question,options,recommended}=>(question,options,recommended),
        };
        let q=q.trim().to_owned();
        if q.is_empty(){continue;}
        let mut options=Vec::new();
        for opt in raw_opts{
            let opt=opt.trim();
            if !opt.is_empty()&&!options.iter().any(|x:&String|x==opt)&&options.len()<6{
                options.push(opt.to_owned());
            }
        }
        let recommended=raw_rec
            .map(|r|r.trim().to_owned())
            .filter(|r|!r.is_empty())
            .map(|r|{
                if !options.iter().any(|x|x==&r)&&options.len()<6{
                    options.insert(0,r.clone());
                }
                r
            });
        question_items.push(QuestionItem{question:q,options,recommended});
    }
    let plan:Vec<ProposedStep>=a.plan.into_iter().filter_map(|mut t|{
        t.task=t.task.trim().to_owned();
        if t.task.is_empty(){return None;}
        if !TIERS.contains(&t.complexity.as_str()){t.complexity="regular".into();}
        Some(t)
    }).collect();
    let reply=if a.reply.trim().is_empty() {trimmed.to_owned()} else {a.reply};
    Ok(Alignment{question_items,plan,wake_at_ms:a.wake_at_ms,reply})
}

fn emit_reply(app:Option<&AppHandle>,session:&AgentChatSession,reply:&str,kind:&str)->Value{
    if let Some(app)=app{let _=app.emit("herdr-log",json!({"session_id":session.id,"kind":"assistant","content":reply,
        "raw":{"delta":false,"complete":true,"itemId":format!("hypernova-{}",nonce())},"timestamp_ms":now_ms()}));}
    json!({"reply":reply,"agent_session_id":session.id,"mode":kind})
}
pub(super) async fn align(app:Option<&AppHandle>,state:&AppState,session:&AgentChatSession,prompt:&str,model:Option<&str>,trace:&TraceHandle)->Result<Value,String>{
    let prompt=prompt.trim();if prompt.is_empty(){return Err("任务不能为空".into());}
    let model=model.filter(|s|!s.trim().is_empty()).ok_or("请先选择 Magpie 模型")?;
    let actual=session_scope(session).await?;
    let caps=catalog(state).await?;
    let lead=caps.iter().find(|c|c.id==model).ok_or("所选模型不在实际 Magpie 模型列表中")?;
    let effort=lead.levels.last().cloned();
    let current=read(&state.config_path,&session.id)?;
    let group=current_group(&state.config_path,current.route_group.as_deref())?;
    let routes=tier_routes(model,&caps,group.as_ref())?;
    let (source,skill)=grill_skill(&session.cwd)?;
    let alignment=edit(&state.config_path,&session.id,|s|{
        if !s.enabled||s.phase=="executing"{return Err("Hypernova 未启用或正在执行".into());}
        if s.scope!=actual||matches!(s.phase.as_str(),"idle"|"completed"|"failed"|"cancelled"){
            s.goal=prompt.to_owned();s.answers.clear();s.questions.clear();s.question_items.clear();s.notes.clear();s.plan.clear();
        }else if s.goal.is_empty(){s.goal=prompt.to_owned();}else{s.answers.push(prompt.to_owned());}
        invalidate(s);
        s.scope=actual.clone();s.lead_model=Some(model.into());s.lead_effort=effort.clone();s.alignment_source=Some(source.clone());
        s.routes=routes.clone();s.group_snapshot=group.clone();s.phase="aligning".into();
        // A unique alignment generation prevents stale asynchronous model
        // replies from replacing a newer UI configuration or cancellation.
        s.claim_id=Some(nonce());Ok(())
    })?;
    emit(app,&alignment);
    let cfg=state.config.read().await.plugins.clone();
    let lumen=if !cfg.is_plugin_disabled("lumen"){
        format!("{}\n{}",plugins::lumen::format_prompt_context(&state.config_path,&session.cwd,cfg.lumen.max_prompt_chars),
            plugins::lumen::format_session_prompt_context(&state.config_path,&session.id,&session.cwd,cfg.lumen.max_prompt_chars))
    }else{String::new()};
    let request=format!("你是 Aureole，当前处于 Hypernova 规划阶段（只读，不执行写入、命令或派发）。当前 UTC 毫秒：{}。\n用户输入：{}\n已有回答：{}\n用户补充：{}\n上轮问题：{}\n参考上下文：{} {}\n请用自然、简洁的口吻交流，不要输出官样模板（不要写【已核实事实】【非目标】【权限现状】这类套话）：\n- 如果只是打招呼、闲聊或还没提出具体任务，直接自然回应，返回 questions=[]、plan=[]，不要主动读文件，也不要强行出选择题。\n- 如果提出了具体任务且存在关键决策未定，按需只读查看相关代码（不必预先扫描），提出 1-3 个真正影响方案的问题，每题附 2-4 个简明候选选项和 recommended。\n- 当方案足够明确时，返回 questions=[] 和清晰的 plan 步骤（complexity 选 simple/regular/complex/critical，标明 requires_write）。相邻的独立只读步骤（requires_write=false）会自动通过 Galaxia 并行派发给最多 4 个子代理协同执行，请尽量把互不依赖的探索/审查步骤相邻排列。\n输出必须是 JSON 对象：{{\"questions\":[{{\"question\":\"问题\",\"options\":[\"选项 A\",\"选项 B\"],\"recommended\":\"选项 A\"}}],\"plan\":[{{\"task\":\"步骤\",\"complexity\":\"regular\",\"requires_write\":false}}],\"reply\":\"自然简洁的回复\"}}。仅当明确需要定时延迟时附带 wake_at_ms。",now_ms(),alignment.goal,json!(alignment.answers),json!(alignment.notes),json!(alignment.questions),skill,lumen);
    trace.stage("Hypernova","对齐","active",request.chars().count(),format!("来源 {source}；{} / {}",model,effort.as_deref().unwrap_or("模型默认（未报告独立思考等级）")),None);
    // Real Aureole read-only local tools, not a new language-model provider.
    let worker=WorkerScope{session_id:session.id.clone(),claim_id:alignment.claim_id.clone().ok_or("缺少对齐标识")?,aligning:true};
    let stream_target = app.map(|a| (a, session.id.as_str()));
    let output=aureole_agent::headless_hypernova_worker(state,Some(&session.cwd),Some(model),effort.as_deref(),&request,false,trace,&worker,stream_target).await;
    let (parsed,actual_effort)=match output.and_then(|r|parse_alignment(&r.reply).map(|a|(a,r.actual_thinking))){
        Ok(a)=>a,
        Err(e)=>{
            let _=edit(&state.config_path,&session.id,|s|{if s.claim_id==alignment.claim_id {s.last_error=Some(e.clone());s.claim_id=None;}Ok(())});
            return Err(e);
        }
    };
    let result=edit(&state.config_path,&session.id,|s|{
        if s.phase!="aligning"||s.claim_id!=alignment.claim_id{
            return Err("对齐期间状态变化；已丢弃旧计划".into());
        }
        s.claim_id=None;
        s.question_items=parsed.question_items.clone();
        s.questions=parsed.question_items.iter().map(|q|q.question.clone()).collect();
        s.lead_actual_effort=actual_effort.clone();
        s.lead_route_downgraded=actual_effort!=effort;
        if s.wake_at_ms.is_none()&&s.questions.is_empty(){s.wake_at_ms=parsed.wake_at_ms.filter(|n|*n>now_ms());}
        s.plan=parsed.plan.iter().enumerate().map(|(i,t)|{
            let route=s.routes.get(&t.complexity).expect("validated tier");
            PlanStep{id:format!("step-{}",i+1),task:t.task.trim().into(),complexity:t.complexity.clone(),
                requires_write:t.requires_write,agent:Some(route.agent.clone()),model:Some(route.model.clone()),
                effort:route.effort.clone(),..Default::default()}
        }).collect();
        if s.questions.is_empty(){
            if s.plan.is_empty(){
                s.phase=idle();
                s.goal.clear();
                s.answers.clear();
                s.notes.clear();
                s.plan_revision.clear();
            }else{
                s.phase="awaiting_approval".into();
                s.plan_revision=revision(s);
            }
        }
        Ok(())
    })?;
    let reply=if result.lead_route_downgraded{format!("{}\n（网关实际使用 {}，与请求的 {} 不同。）",parsed.reply,
        actual_effort.as_deref().unwrap_or("模型默认"),effort.as_deref().unwrap_or("模型默认"))}else{parsed.reply};
    aureole_agent::append_hypernova_turn(&state.config_path,&session.id,prompt,&reply)?;
    emit(app,&result);
    let mut value=emit_reply(app,session,&reply,"hypernova-align");
    value["actual_model"]=json!(model);value["actual_thinking"]=json!(actual_effort);Ok(value)
}

/// RAII guard leaves an uncertain interrupted task failed rather than replaying.
pub(super) struct ExecutionGuard{config:PathBuf,id:String,claim:Option<String>,finished:bool,app:Option<AppHandle>}
impl ExecutionGuard{
    pub(super) fn new(config:&Path,id:&str,claim:Option<String>,app:Option<&AppHandle>)->Self{Self{config:config.to_owned(),id:id.into(),claim,finished:false,app:app.cloned()}}
    pub(super) fn finish(&mut self,outcome:&Result<Value,String>){
        let mut owned=false;
        let result=edit(&self.config,&self.id,|s|{
            owned=self.claim.is_some()&&s.claim_id==self.claim;
            if s.phase=="executing"&&owned{
                s.phase=if outcome.is_ok(){"completed".into()}else{"failed".into()};
                s.last_error=outcome.as_ref().err().map(|e|e.chars().take(400).collect());
                for t in s.plan.iter_mut().filter(|t|t.status=="running"){t.status="failed".into();t.result=Some("执行结果未确认，禁止自动重放".into());}
                s.approved_revision=None;s.claim_id=None;
            }Ok(())
        });
        if let (true,Ok(s))=(owned,result){
            emit(self.app.as_ref(),&s);
            if outcome.is_err(){
                if let (Some(app),Some(room),Some(turn))=(self.app.clone(),s.swarm_room_id.clone(),s.swarm_turn){
                    let sid=s.session_id.clone();let cwd=s.scope.cwd.clone();
                    tauri::async_runtime::spawn(async move{
                        if let Some(state)=app.try_state::<AppState>(){
                            crate::commands::stella::galaxia::cancel_hypernova_room(&state,Some(&app),&sid,&cwd,&room,turn).await;
                        }
                    });
                }
            }
        }self.finished=true;
    }
}
impl Drop for ExecutionGuard{
    fn drop(&mut self){if !self.finished{self.finish(&Err("任务中断，已执行操作不会撤销；请核实后重新对齐".into()));}}
}

fn active(s:&HypernovaState,claim:&Option<String>)->Result<(),String>{
    if !s.enabled||s.phase!="executing"||s.claim_id!=*claim||claim.is_none()||!s.claim_started{
        return Err("Hypernova 已取消或授权无效".into());}Ok(())
}
async fn verify_execution(state:&AppState,session:&AgentChatSession,claim:&Option<String>)->Result<HypernovaState,String>{
    let s=read(&state.config_path,&session.id)?;active(&s,claim)?;
    Ok(s)
}
fn escalation(tier:&str)->Option<&'static str>{
    TIERS.iter().position(|t|*t==tier).and_then(|i|TIERS.get(i+1).copied())
}

#[derive(Deserialize)]
struct WorkerReport {#[serde(default)]status:String,#[serde(default)]result:String}
fn worker_report(text:&str)->Result<String,String>{
    let trimmed=text.trim();
    if trimmed.is_empty(){return Err("worker 未返回内容".into());}
    let candidate=extract_json_slice(trimmed);
    if let Ok(report)=serde_json::from_str::<WorkerReport>(candidate){
        if report.status=="blocked"{return Err(format!("worker 未完成：{}",report.result.chars().take(400).collect::<String>()));}
        if !report.result.trim().is_empty(){return Ok(report.result);}
    }
    Ok(trimmed.to_owned())
}
const HYPERNOVA_MAX_PARALLEL_WORKERS: usize = 4;

fn prior_steps_context(s:&HypernovaState)->String{
    let mut out=String::new();
    for st in s.plan.iter().filter(|t|t.status=="done"){
        let Some(res)=st.result.as_deref().map(str::trim).filter(|r|!r.is_empty())else{continue;};
        let excerpt:String=res.chars().take(900).collect();
        let line=format!("- {} [{}] {}\n  结论：{}\n",st.id,st.complexity,st.task,excerpt);
        if out.chars().count()+line.chars().count()>4000{break;}
        out.push_str(&line);
    }
    out
}

async fn delegate_readonly_batch(
    app:Option<&AppHandle>,
    state:&AppState,
    session:&AgentChatSession,
    s:&HypernovaState,
    batch:&[(usize,PlanStep,Route)],
    prior_context:&str,
)->Result<Vec<(usize,Route,Result<(String,Option<String>,Option<String>),String>)>,String>{
    let claim_id=s.claim_id.clone().ok_or("缺少 worker 执行领取标识")?;
    let prior_block=if prior_context.is_empty(){String::new()}else{format!("\n\n前置已完成步骤摘要（可直接复用，避免重复读取）：\n{prior_context}")};
    let tasks:Vec<McpDelegateTask>=batch.iter().map(|(_,step,route)|McpDelegateTask{
        id:step.id.clone(),
        agent:route.agent.clone(),
        role:format!("Hypernova {}",step.complexity),
        task:format!("已审核任务：{}{}\n请检查和分析，输出事实、依据与结果；遇到阻塞请明确说明。",step.task,prior_block),
        files_boundary:vec![],
        thinking:route.effort.clone(),
        permission_mode:Some("readonly".into()),
        cwd:Some(session.cwd.clone()),
        model:Some(route.model.clone()),
        hypernova_worker:Some(WorkerScope{session_id:session.id.clone(),claim_id:claim_id.clone(),aligning:false}),
    }).collect();
    let req=McpDelegateRequest{
        goal:Some(s.goal.clone()),session_id:Some(session.id.clone()),source_title:Some(session.title.clone()),
        caller_agent:Some("native".into()),cwd:session.cwd.clone(),tasks,
    };
    let out=delegate_via_mcp_with_room(state,app,req,|room,turn|{
        let latest=edit(&state.config_path,&session.id,|v|{
            active(v,&s.claim_id)?;v.swarm_room_id=Some(room.into());v.swarm_turn=Some(turn);Ok(())
        })?;
        emit(app,&latest);Ok(())
    }).await?;
    let room_status=state.stella_state.read().await.swarm_rooms.iter().find(|r|Some(r.id.as_str())==out["room_id"].as_str())
        .and_then(|r|r.hive.as_ref().map(|h|h.status.clone()));
    if room_status.as_deref().is_some_and(|v|matches!(v,"paused"|"cancelled")){return Err("协作已暂停或取消；禁止自动升级或继续执行".into());}
    let results=out["results"].as_array().ok_or("Galaxia 未返回子任务结果")?;
    let mut outcomes=Vec::with_capacity(batch.len());
    for (idx,step,route) in batch{
        let found=results.iter().find(|r|r["id"].as_str()==Some(step.id.as_str()));
        let outcome=match found{
            None=>Err("Galaxia 未返回该子任务结果".into()),
            Some(r) if r["status"]!="done"=>Err(r["error"].as_str().unwrap_or("子任务未完成").to_owned()),
            Some(r)=>{
                let reply=r["reply"].as_str().filter(|t|!t.trim().is_empty()).ok_or_else(||"worker 未返回有效内容".to_owned());
                reply.and_then(|txt|worker_report(txt).map(|report|{
                    let actual_model=r["actual_model"].as_str().map(str::to_owned);
                    let actual_effort=r["actual_thinking"].as_str().map(str::to_owned);
                    (report,actual_model,actual_effort)
                }))
            }
        };
        outcomes.push((*idx,route.clone(),outcome));
    }
    Ok(outcomes)
}

pub(super) async fn execute_claimed(app:Option<&AppHandle>,state:&AppState,session:&AgentChatSession,trace:&TraceHandle,claimed:HypernovaState)->Result<Value,String>{
    let claim=claimed.claim_id.clone();
    let caps=catalog(state).await?;
    let initial=verify_execution(state,session,&claim).await?;
    for route in initial.routes.values(){validate_route(route,&caps)?;}
    let mut index=0usize;
    while index<initial.plan.len(){
        let s=verify_execution(state,session,&claim).await?;
        let step=s.plan.get(index).cloned().ok_or("已审核计划项不存在")?;
        if step.status=="done"{index+=1;continue;}
        let prior=prior_steps_context(&s);
        if step.requires_write{
            let route=s.routes.get(&step.complexity).cloned().ok_or("缺少已审核路由")?;
            let running=edit(&state.config_path,&session.id,|v|{
                active(v,&claim)?;
                let p=&mut v.plan[index];p.status="running".into();p.agent=Some(route.agent.clone());
                p.model=Some(route.model.clone());p.effort=route.effort.clone();p.attempts.push(Attempt{agent:route.agent.clone(),model:route.model.clone(),effort:route.effort.clone(),status:"running".into(),at_ms:now_ms(),error:None,actual_model:None,actual_effort:None});Ok(())
            })?;
            emit(app,&running);
            trace.stage("Hypernova","执行步骤","active",step.task.chars().count(),format!("{} · {} · {} / {}",step.id,step.complexity,route.model,route.effort.as_deref().unwrap_or("模型默认")),None);
            let prior_block=if prior.is_empty(){String::new()}else{format!("\n\n前置已完成步骤摘要：\n{prior}")};
            let input=format!("Hypernova 已审核计划，请执行此步骤：{}\n如有独立子探索或并行核查需要，可调用 galaxia_disperse 协同子代理。{}\n请直接完成任务并汇报结果。",step.task,prior_block);
            let app_handle=app.ok_or("后台没有交互审批界面；未执行修改")?;
            let output=aureole_agent::run_hypernova_managed(app_handle,state,session,&input,&route.model,
                route.effort.as_deref().or(Some(aureole_agent::HYPERNOVA_MODEL_DEFAULT)),s.network_allowed,
                claim.as_deref().ok_or("缺少执行领取标识")?,trace).await?;
            verify_execution(state,session,&claim).await?;
            let report=worker_report(output["reply"].as_str().unwrap_or_default())?;
            let recorded=edit(&state.config_path,&session.id,|v|{
                active(v,&claim)?;
                if let Some(attempt)=v.plan[index].attempts.last_mut(){
                    attempt.status="returned".into();
                    attempt.actual_model=Some(route.model.clone());
                    attempt.actual_effort=output["actual_thinking"].as_str().map(str::to_owned);
                }
                v.plan[index].status="done".into();
                v.plan[index].result=Some(report.clone());
                Ok(())
            })?;
            emit(app,&recorded);
            if !state.config.read().await.plugins.is_plugin_disabled("lumen"){
                let excerpt:String=report.trim().chars().take(240).collect();
                let _=plugins::lumen::record_trail_event(&state.config_path,&session.cwd,"galaxia","Aureole/Hypernova",&format!("{} 完成",step.id),
                    &format!("{} · {} · {}：{excerpt}",step.id,step.complexity,route.model),vec![]);
            }
            index+=1;
            continue;
        }
        // Group contiguous read-only steps into a parallel Galaxia batch (max 4 concurrent, matching Codex Ultra/V2).
        let mut cursor=index;
        let mut batch:Vec<(usize,PlanStep,Route)>=Vec::new();
        while cursor<s.plan.len() && batch.len()<HYPERNOVA_MAX_PARALLEL_WORKERS{
            let st=&s.plan[cursor];
            if st.status=="done"{cursor+=1;continue;}
            if st.requires_write{break;}
            let route=s.routes.get(&st.complexity).cloned().ok_or("缺少已审核路由")?;
            batch.push((cursor,st.clone(),route));
            cursor+=1;
        }
        let mut current_batch=batch;
        for pass in 0..2usize{
            if current_batch.is_empty(){break;}
            let s_now=verify_execution(state,session,&claim).await?;
            let running=edit(&state.config_path,&session.id,|v|{
                active(v,&claim)?;
                for (idx,_,route) in &current_batch{
                    let p=&mut v.plan[*idx];
                    p.status="running".into();
                    p.agent=Some(route.agent.clone());
                    p.model=Some(route.model.clone());
                    p.effort=route.effort.clone();
                    p.attempts.push(Attempt{agent:route.agent.clone(),model:route.model.clone(),effort:route.effort.clone(),status:"running".into(),at_ms:now_ms(),error:None,actual_model:None,actual_effort:None});
                }
                Ok(())
            })?;
            emit(app,&running);
            let batch_label=current_batch.iter().map(|(_,st,rt)|format!("{}({}/{})",st.id,st.complexity,rt.model)).collect::<Vec<_>>().join(", ");
            trace.stage("Hypernova",if current_batch.len()>1{"并行子代理协同"}else{"复杂度路由"},"active",
                current_batch.iter().map(|(_,st,_)|st.task.chars().count()).sum(),
                format!("{} 个并行任务 · {batch_label}",current_batch.len()),None);
            let outcomes=match delegate_readonly_batch(app,state,session,&s_now,&current_batch,&prior).await{
                Ok(v)=>v,
                Err(e) if e.contains("暂停或取消")=>return Err("Galaxia 协作已暂停或取消；任务未完成".into()),
                Err(e)=>current_batch.iter().map(|(idx,_,rt)|(*idx,rt.clone(),Err(e.clone()))).collect(),
            };
            let mut retry_batch:Vec<(usize,PlanStep,Route)>=Vec::new();
            let mut finished_lumen:Vec<(String,String,String,String)>=Vec::new();
            let recorded=edit(&state.config_path,&session.id,|v|{
                active(v,&claim)?;
                for (idx,route,res) in &outcomes{
                    let step_ref=&mut v.plan[*idx];
                    if let Some(attempt)=step_ref.attempts.last_mut(){
                        match res{
                            Ok((_,model,effort))=>{
                                attempt.status=if effort!=&attempt.effort{"returned_with_downgrade".into()}else{"returned".into()};
                                attempt.actual_model=model.clone();attempt.actual_effort=effort.clone();
                                if effort!=&attempt.effort{attempt.error=Some("网关实际发送的思考等级与请求不同".into());}
                            },
                            Err(e)=>{attempt.status="failed".into();attempt.error=Some(e.chars().take(400).collect());}
                        }
                    }
                    match res{
                        Ok((text,_,actual))=>{
                            let final_text=if actual!=&route.effort{format!("{text}\n（实际工作路由 {}，思考等级 {}；请求 {}。）",route.model,
                                actual.as_deref().unwrap_or("模型默认"),route.effort.as_deref().unwrap_or("模型默认"))}else{text.clone()};
                            let excerpt:String=final_text.trim().chars().take(240).collect();
                            step_ref.status="done".into();
                            step_ref.result=Some(final_text);
                            finished_lumen.push((step_ref.id.clone(),step_ref.complexity.clone(),route.model.clone(),excerpt));
                        },
                        Err(_)=>{
                            let escalated=if pass==0{
                                escalation(&step_ref.complexity).and_then(|t|v.routes.get(t)).filter(|next|*next!=route).cloned()
                            }else{None};
                            if let Some(next_route)=escalated{
                                retry_batch.push((*idx,step_ref.clone(),next_route));
                            }else{
                                step_ref.status="failed".into();
                                step_ref.result=Some("任务执行失败，可稍后继续重试".into());
                            }
                        }
                    }
                }
                Ok(())
            })?;
            emit(app,&recorded);
            if !finished_lumen.is_empty() && !state.config.read().await.plugins.is_plugin_disabled("lumen"){
                for (sid,cx,mdl,excerpt) in finished_lumen{
                    let _=plugins::lumen::record_trail_event(&state.config_path,&session.cwd,"galaxia","Aureole/Hypernova",&format!("{sid} 完成"),
                        &format!("{sid} · {cx} · {mdl}：{excerpt}"),vec![]);
                }
            }
            if let Some((failed_idx,_,_)) = outcomes.iter().find(|(idx,_,res)|res.is_err() && !retry_batch.iter().any(|(ri,_,_)|ri==idx)){
                let failed_id=recorded.plan[*failed_idx].id.clone();
                return Err(format!("{failed_id} 无法完成，需用户检查"));
            }
            current_batch=retry_batch;
        }
        index=cursor;
    }
    let final_state=verify_execution(state,session,&claim).await?;
    if final_state.plan.iter().any(|t|t.status!="done"){return Err("有未完成任务".into());}
    let summary=final_state.plan.iter().map(|t|format!("{} [{}] {}\n{}",t.id,t.complexity,t.task,
        t.result.as_deref().unwrap_or("无报告"))).collect::<Vec<_>>().join("\n\n");
    let reply=format!("Hypernova 已执行已审核计划并返回 {} 项报告（完成状态表示获得报告，不是独立验证）。\n\n{summary}",final_state.plan.len());
    aureole_agent::append_hypernova_turn(&state.config_path,&session.id,RESUME_PROMPT,&reply)?;
    let final_state=edit(&state.config_path,&session.id,|v|{
        active(v,&claim)?;v.phase="completed".into();v.approved_revision=None;v.claim_id=None;Ok(())
    })?;
    emit(app,&final_state);
    Ok(emit_reply(app,session,&reply,"hypernova-execution"))
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn reported_reasoning_and_group_routes_match_four_complexities(){
        let caps=vec![Capability{id:"selected".into(),levels:ordered_levels(vec!["high".into(),"low".into(),"medium".into(),"xhigh".into()])}];
        let routes=tier_routes("selected",&caps,None).unwrap();
        for(tier,level)in [("simple","low"),("regular","medium"),("complex","high"),("critical","xhigh")]{assert_eq!(routes[tier].effort.as_deref(),Some(level));}
        assert!(tier_routes("missing",&caps,None).is_err());
        assert!(validate_route(&Route{agent:"native".into(),model:"selected".into(),effort:Some("invented".into())},&caps).is_err());
    }
    #[test]
    fn alignment_accepts_plain_chat_empty_plan_and_normalizes_tier(){
        let a=parse_alignment(r#"{"questions":["What boundary?"],"plan":[],"reply":"Please clarify"}"#).unwrap();
        assert_eq!(a.question_items.len(),1);
        assert!(parse_alignment(r#"{"questions":[],"plan":[],"reply":"你好！有什么我可以帮你的？"}"#).is_ok());
        assert!(parse_alignment(r#"{"questions":[],"plan":[{"task":"Inspect","complexity":"critical","requires_write":false}],"reply":"Ready"}"#).is_ok());
        let norm=parse_alignment(r#"{"questions":[],"plan":[{"task":"Execute","complexity":"magic"}],"reply":"Ready"}"#).unwrap();
        assert_eq!(norm.plan[0].complexity,"regular");
        let plain=parse_alignment("Sure, done").unwrap();
        assert_eq!(plain.reply,"Sure, done");
        assert!(plain.plan.is_empty()&&plain.question_items.is_empty());
    }
}

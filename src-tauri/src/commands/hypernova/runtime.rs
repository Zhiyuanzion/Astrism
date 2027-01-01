use super::*;
use crate::commands::aureole_agent;

#[derive(Debug,Clone)]
pub(super) struct Capability{pub id:String,pub levels:Vec<String>}
pub(super) async fn catalog(state:&AppState)->Result<Vec<Capability>,String>{
    let items=plugins::gateway::models(state).await?;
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
    if let (Some(cap),Some(effort))=(caps.iter().find(|c|c.id==route.model),&route.effort){
        if !cap.levels.is_empty() && !cap.levels.contains(effort){return Err(format!("{} 不支持思考等级 {effort}",route.model));}
    }
    Ok(())
}
fn tier_routes(lead:&str,caps:&[Capability],group:Option<&RouteGroup>)->Result<BTreeMap<String,Route>,String>{
    let levels=caps.iter().find(|c|c.id==lead).map(|c|c.levels.as_slice()).unwrap_or(&[]);
    let mut routes:BTreeMap<String,Route>=TIERS.iter().enumerate().map(|(i,tier)|{
        let n=levels.len();
        let level=if n==0{None}else{levels.get((n-1)*i/3).cloned()};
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

/// Alignment is the normal Aureole Plan turn, including its existing
/// interactive question tool and Markdown proposal. The mode only supplies
/// the initial goal and the requested grill-me working method.
pub(super) async fn align(app:Option<&AppHandle>,state:&AppState,session:&AgentChatSession,prompt:&str,model:Option<&str>,trace:&TraceHandle)->Result<Value,String>{
    let app=app.ok_or("没有 Aureole 桌面会话")?;
    let model=model.filter(|s|!s.trim().is_empty()).ok_or("请先选择模型")?;
    let actual=session_scope(session).await?;
    let caps=catalog(state).await.unwrap_or_default();
    let effort=caps.iter().find(|c|c.id==model).and_then(|lead|lead.levels.last().cloned());
    let native_goal=crate::commands::aureole_state::read(&state.config_path,&session.id)?.goal;
    let alignment=edit(&state.config_path,&session.id,|s|{
        if !s.enabled||s.phase=="executing"{return Err("Hypernova 未启用或正在执行".into());}
        // A surviving alignment marker may be from an interrupted previous turn.
        if s.phase=="aligning" && s.claim_id.is_some(){s.timer.interrupt(s.updated_at_ms);}
        if s.goal.is_empty() || matches!(s.phase.as_str(),"idle"|"completed"|"failed"|"cancelled") {
            s.goal=prompt.to_owned();s.plan.clear();s.timer=TaskTimer::default();
        }else if !native_goal.is_empty(){
            s.goal=native_goal.clone();
        }
        s.plan.clear();
        invalidate(s);
        s.scope=actual.clone();s.lead_model=Some(model.into());s.lead_effort=effort.clone();
        s.alignment_source=Some("Aureole /plan + grill-me".into());
        s.phase="aligning".into();
        s.claim_id=Some(nonce());Ok(())
    })?;
    emit(Some(app),&alignment);
    let ordinary=crate::commands::aureole_state::set_goal(&state.config_path,&session.id,&alignment.goal)?;
    crate::commands::aureole_state::emit(Some(app),&ordinary);
    let ordinary=crate::commands::aureole_state::clear_proposal(&state.config_path,&session.id)?;
    crate::commands::aureole_state::emit(Some(app),&ordinary);
    let claim=alignment.claim_id.as_deref().ok_or("缺少对齐标识")?;
    let output=aureole_agent::run_hypernova_alignment(app,state,session,prompt,model,
        effort.as_deref().or(Some(aureole_agent::HYPERNOVA_MODEL_DEFAULT)), &alignment.goal,claim,trace).await;
    let output=match output {
        Ok(v)=>v,
        Err(e)=>{
            let _=edit(&state.config_path,&session.id,|s|{
                if s.claim_id==alignment.claim_id {s.last_error=Some(e.clone());s.phase="failed".into();s.claim_id=None;}
                Ok(())
            });
            return Err(e);
        }
    };
    let proposal=output["reply"].as_str().and_then(crate::commands::aureole_state::extract_proposed_plan);
    let result=edit(&state.config_path,&session.id,|s|{
        if s.phase!="aligning"||s.claim_id!=alignment.claim_id{return Err("对齐已取消".into());}
        s.claim_id=None;
        s.lead_actual_effort=output["actual_thinking"].as_str().map(str::to_owned);
        s.lead_route_downgraded=s.lead_actual_effort!=s.lead_effort;
        // A snapshot is retained for the existing durable approval/alarm
        // mechanism, not a second task graph. The Agent owns its checklist.
        if let Some(markdown)=proposal.as_ref(){
            s.plan=vec![ApprovedPlan{task:markdown.clone()}];
            s.phase="awaiting_approval".into();
            s.plan_revision=revision(s);
        }else{
            s.phase=idle();s.plan_revision.clear();
        }
        Ok(())
    })?;
    if let Some(markdown)=proposal {
        let ordinary=crate::commands::aureole_state::propose(&state.config_path,&session.id,&session.cwd,markdown)?;
        crate::commands::aureole_state::emit(Some(app),&ordinary);
    }
    emit(Some(app),&result);
    Ok(output)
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
                s.approved_revision=None;s.claim_id=None;s.claim_started=false;s.wake_at_ms=None;
            }Ok(())
        });
        if let (true,Ok(s))=(owned,result){
            emit(self.app.as_ref(),&s);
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
/// Read the host clock on demand, so a changing timestamp never rewrites
/// the conversation prefix or causes an extra model invocation.
pub(crate) fn timer_definition()->Value{
    json!({"type":"function","function":{
        "name":"hypernova_timer",
        "description":"Query the current Hypernova task clock: overall elapsed milliseconds, accumulated active turn time (excluding scheduled waits and approval gaps), current active turn time, and whether interrupted time is a lower bound. Read-only; does not set a deadline.",
        "parameters":{"type":"object","properties":{},"additionalProperties":false}
    }})
}
pub(crate) fn read_timer(state:&AppState,session:&AgentChatSession)->Result<Value,String>{
    let s=read(&state.config_path,&session.id)?;
    let mut result=s.timer.snapshot(now_ms());
    result["phase"]=json!(s.phase);
    Ok(result)
}

/// The scheduling tool requests a continuation through the existing
/// durable wake pump. It does not start another agent or bypass current claim.
pub(crate) fn wake_definition()->Value{
    json!({"type":"function","function":{
        "name":"hypernova_schedule_wake",
        "description":"在当前持续任务结束本轮后，预约下一次唤醒。等待外部状态或需要以后继续时使用；普通长时间执行不需要反复设闹钟。提供 UTC 毫秒时间或相对秒数之一。",
        "parameters":{"type":"object","properties":{
            "wake_at_ms":{"type":"integer","minimum":1},
            "delay_seconds":{"type":"integer","minimum":1}
        },"additionalProperties":false}
    }})
}
pub(crate) fn schedule_wake(app:Option<&AppHandle>,state:&AppState,session:&AgentChatSession,claim:&str,args:&Value)->Result<Value,String>{
    let now=now_ms();
    let at=match (args["wake_at_ms"].as_u64(),args["delay_seconds"].as_u64()){
        (Some(at),None)=>at,
        (None,Some(seconds))=>now.checked_add(seconds.checked_mul(1000).ok_or("唤醒时间溢出")?).ok_or("唤醒时间溢出")?,
        _=>return Err("请提供 wake_at_ms 或 delay_seconds 之一".into()),
    };
    if at<=now{return Err("唤醒时间必须在未来".into());}
    let next=edit(&state.config_path,&session.id,|s|{
        active(s,&Some(claim.to_owned()))?;
        s.wake_at_ms=Some(at);
        s.plan_revision=revision(s);
        s.approved_revision=Some(s.plan_revision.clone());
        Ok(())
    })?;
    emit(app,&next);
    Ok(json!({"ok":true,"wake_at_ms":at,"message":"本轮结束后将按此时间继续已批准目标"}))
}

pub(super) async fn execute_claimed(app:Option<&AppHandle>,state:&AppState,session:&AgentChatSession,trace:&TraceHandle,claimed:HypernovaState)->Result<Value,String>{
    let app=app.ok_or("没有 Aureole 桌面会话")?;
    let claim=claimed.claim_id.clone();
    let initial=verify_execution(state,session,&claim).await?;
    let model=initial.lead_model.as_deref().ok_or("缺少已选择的主模型")?;
    let current_goal=crate::commands::aureole_state::read(&state.config_path,&session.id)?.goal;
    let goal=if current_goal.is_empty(){initial.goal.as_str()}else{current_goal.as_str()};
    let plan=initial.plan.iter().map(|s|s.task.as_str()).collect::<Vec<_>>();
    let group=current_group(&state.config_path,initial.route_group.as_deref())?;
    let caps=catalog(state).await.unwrap_or_default();
    let routes=json!(tier_routes(model,&caps,group.as_ref())?);
    let instructions=format!(
        "用户已批准当前目标和计划。目标：{}
批准的方案（供执行参考，不是代码逐步调度指令）：{}
当前路由组：{}
按任务复杂度和独立性决定自己执行还是使用现有 Galaxia 分光或项目群聊工具；分派时使用实际 Agent、model、thinking 参数，适合时并行。不要为了用工具而建群或派发。使用 update_plan 管理自己的进度；按需通过 Lumen 接续上下文。遇到等待条件可调用 hypernova_schedule_wake，保留已完成工作，不能假装任务已完成。需要知道任务已耗时多久时，调用 hypernova_timer；完成时返回具体结果、验证证据及仍未完成项。IRIS 在执行期间不提供，结束后可按需生成报告。",
        goal,json!(plan),routes);
    trace.stage("Hypernova","持续执行","active",instructions.chars().count(),format!("Aureole · {}",model),None);
    let output=aureole_agent::run_hypernova_managed(app,state,session,RESUME_PROMPT,
        model,initial.lead_effort.as_deref().or(Some(aureole_agent::HYPERNOVA_MODEL_DEFAULT)),
        goal,&instructions,claim.as_deref().ok_or("缺少执行领取标识")?,trace).await?;
    verify_execution(state,session,&claim).await?;
    let outstanding=output["plan"].as_array().is_some_and(|steps|
        steps.iter().any(|step|step["status"]!="completed"));
    let final_state=edit(&state.config_path,&session.id,|s|{
        active(s,&claim)?;
        s.lead_actual_effort=output["actual_thinking"].as_str().map(str::to_owned);
        s.lead_route_downgraded=s.lead_actual_effort!=s.lead_effort;
        s.claim_id=None;s.claim_started=false;
        if s.wake_at_ms.is_some(){
            s.phase="waiting".into();
            s.plan_revision=revision(s);
            s.approved_revision=Some(s.plan_revision.clone());
        }else{
            s.approved_revision=None;
            s.phase=if outstanding{"failed".into()}else{"completed".into()};
            s.last_error=outstanding.then(||"Agent 仍有未完成计划，可继续执行".into());
        }
        Ok(())
    })?;
    emit(Some(app),&final_state);
    Ok(output)
}

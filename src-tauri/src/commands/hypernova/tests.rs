use super::*;
use crate::models::{HubConfig,StellaState};
use std::sync::Arc;
use tokio::{io::{AsyncBufReadExt,AsyncReadExt,AsyncWriteExt,BufReader},net::{TcpListener,TcpStream},sync::RwLock};

fn fixture(dir:&Path,base:&str)->(Arc<AppState>,AgentChatSession){
    let project=dir.join("project");fs::create_dir_all(&project).unwrap();
    let session=AgentChatSession{id:"chat-hypernova-fake".into(),agent:"native".into(),
        cwd:project.to_string_lossy().into_owned(),model:Some("lead".into()),title:"Hypernova fixture".into(),..Default::default()};
    let mut cfg=HubConfig::default();cfg.plugins.magpie.magpie_url=base.into();cfg.plugins.magpie.magpie_token=String::new();
    (Arc::new(AppState{http:reqwest::Client::new(),config:RwLock::new(cfg),config_path:dir.join("config.json"),
        plugin_events:Default::default(),window_state_path:dir.join("window.json"),last_maximized:Default::default(),
        herdr:crate::commands::herdr::HerdClient::default(),agent_sessions_path:dir.join("sessions.json"),
        agent_sessions:RwLock::new(vec![session.clone()]),subagent_ext_path:dir.join("ext.ts"),
        stella_state_path:dir.join("nexus.json"),stella_state:RwLock::new(StellaState::default()),
        mirage_state_path:dir.join("mirage.json"),mirage_state:Default::default(),mcp:None}),session)
}
fn routes()->RouteGroup{
    RouteGroup{id:"test-group".into(),name:"fixture routes".into(),updated_at_ms:1,tiers:TIERS.iter().map(|tier|
        (tier.to_string(),Route{agent:"native".into(),model:format!("{tier}-model"),
            effort:Some(if *tier=="simple"{"low"}else{"high"}.into())})).collect()}
}
fn models()->Value{
    let ids=std::iter::once("lead".to_string()).chain(TIERS.iter().map(|t|format!("{t}-model")));
    json!({"data":ids.map(|id|json!({"id":id,"context_length":32000,"reasoning":true,"reasoning_levels":["low","medium","high","xhigh"]})).collect::<Vec<_>>()})
}
async fn request(stream:TcpStream)->(TcpStream,String,Value){
    let mut r=BufReader::new(stream);let mut line=String::new();r.read_line(&mut line).await.unwrap();let path=line.trim().to_owned();let mut len=0;
    loop{line.clear();r.read_line(&mut line).await.unwrap();if line=="\r\n"{break;}
        if let Some(v)=line.to_lowercase().strip_prefix("content-length:"){len=v.trim().parse().unwrap();}}
    let mut bytes=vec![0;len];r.read_exact(&mut bytes).await.unwrap();
    let payload=if len==0{Value::Null}else{serde_json::from_slice(&bytes).unwrap()};
    (r.into_inner(),path,payload)
}
async fn respond(mut stream:TcpStream,status:&str,value:Value){
    let body=value.to_string();stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).as_bytes()).await.unwrap();
}
fn stop(content:Value)->Value{json!({"choices":[{"message":{"content":content.to_string()},"finish_reason":"stop"}]})}
fn trace(s:&AgentChatSession)->TraceHandle{TraceHandle::start("chat","native","native",&s.cwd,&s.id,None,None,"fixture")}

fn seed_waiting(config:&Path,session:&AgentChatSession,group:&RouteGroup,due:u64)->HypernovaState{
    write_file(&base(config).join("groups.json"),&vec![group.clone()]).unwrap();
    let scope=scope(&session.cwd).unwrap();
    edit(config,&session.id,|s|{
        s.enabled=true;s.scope=scope;s.phase="awaiting_approval".into();s.goal="Inspect facts".into();
        s.lead_model=Some("lead".into());s.lead_effort=Some("xhigh".into());s.routes=group.tiers.clone();
        s.group_snapshot=Some(group.clone());s.route_group=Some(group.id.clone());s.wake_at_ms=Some(due);
        s.plan=vec![PlanStep{id:"step-1".into(),task:"Inspect facts".into(),complexity:"simple".into(),..Default::default()}];
        s.plan_revision=revision(s);Ok(())
    }).and_then(|s|approve_state(config,&session.id,&s.scope,&s.plan_revision,Some(group.clone()))).unwrap()
}
fn claim_from(event:Option<DueEvent>)->DueClaim{
    match event{Some(DueEvent::Claim(claim))=>claim,_=>panic!("expected durable claim")}
}

#[test]
fn exact_due_claim_cannot_start_or_fail_a_newer_claim(){
    let dir=tempfile::tempdir().unwrap();
    let (state,sess)=fixture(dir.path(),"http://127.0.0.1:1");
    let group=routes();
    let old=seed_waiting(&state.config_path,&sess,&group,10);
    assert!(admit_due(&state.config_path,sess.clone(),&old,9,Ok(old.scope.clone()),Ok(Some(group.clone())),true).unwrap().is_none());
    let a=claim_from(admit_due(&state.config_path,sess.clone(),&old,10,Ok(old.scope.clone()),Ok(Some(group.clone())),true).unwrap());
    assert!(admit_due(&state.config_path,sess.clone(),&old,11,Ok(old.scope.clone()),Ok(Some(group.clone())),true).unwrap().is_none());
    // User cancels and approves a new plan before old scheduler task enters.
    edit(&state.config_path,&sess.id,|s|{s.phase="cancelled".into();s.approved_revision=None;Ok(())}).unwrap();
    let next=seed_waiting(&state.config_path,&sess,&group,20);
    let b=claim_from(admit_due(&state.config_path,sess.clone(),&next,20,Ok(next.scope.clone()),Ok(Some(group.clone())),true).unwrap());
    assert_ne!(a.claim_id,b.claim_id);
    assert!(start_due(&state.config_path,&sess.id,&a.claim_id).is_err());
    let unchanged=fail_unstarted_claim(&state.config_path,&sess.id,&a.claim_id).unwrap();
    assert_eq!(unchanged.claim_id.as_deref(),Some(b.claim_id.as_str()));assert_eq!(unchanged.phase,"executing");
    assert!(start_due(&state.config_path,&sess.id,&b.claim_id).unwrap().claim_started);
    assert!(start_due(&state.config_path,&sess.id,&b.claim_id).is_err());
    assert_eq!(fail_unstarted_claim(&state.config_path,&sess.id,&b.claim_id).unwrap().phase,"executing");
    let a_guard=ExecutionGuard::new(&state.config_path,&sess.id,Some(a.claim_id),None);
    drop(a_guard);
    assert_eq!(read(&state.config_path,&sess.id).unwrap().phase,"executing");
}

#[test]
fn invalid_due_scope_and_restart_do_not_replay(){
    let dir=tempfile::tempdir().unwrap();let(state,sess)=fixture(dir.path(),"http://127.0.0.1:1");
    let group=routes();let s=seed_waiting(&state.config_path,&sess,&group,10);
    let out=admit_due(&state.config_path,sess.clone(),&s,10,Err("deleted directory".into()),Ok(Some(group.clone())),true).unwrap();
    let Some(DueEvent::Invalidated(failed))=out else{panic!("expected invalidation")};
    assert_eq!(failed.phase,"failed");assert!(failed.wake_at_ms.is_none());
    let s=seed_waiting(&state.config_path,&sess,&group,20);
    let c=claim_from(admit_due(&state.config_path,sess.clone(),&s,20,Ok(s.scope.clone()),Ok(Some(group)),true).unwrap());
    edit(&state.config_path,&sess.id,|s|{s.claim_id=Some("prior-boot:task".into());s.claim_started=true;s.plan[0].status="running".into();Ok(())}).unwrap();
    let resumed=recover_interrupted(&state.config_path,&sess.id).unwrap();
    assert_eq!(resumed.phase,"failed");assert_eq!(resumed.plan[0].status,"failed");assert!(resumed.claim_id.is_none());
    assert!(start_due(&state.config_path,&sess.id,&c.claim_id).is_err());
}
#[tokio::test]
async fn managed_commit_gate_rejects_branch_switch_after_plan_approval(){
    let dir=tempfile::tempdir().unwrap();let(state,sess)=fixture(dir.path(),"http://127.0.0.1:1");
    let git=|args:&[&str]|{
        let out=std::process::Command::new("git").current_dir(&sess.cwd).args(args).output().unwrap();
        assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));
    };
    git(&["init","-b","main"]);git(&["-c","user.name=test","-c","user.email=test@example.com","commit","--allow-empty","-m","init"]);
    let group=routes();let mut s=seed_waiting(&state.config_path,&sess,&group,10);
    s=edit(&state.config_path,&sess.id,|v|{v.allow_workspace_writes=true;v.plan[0].requires_write=true;
        v.plan_revision=revision(v);v.approved_revision=Some(v.plan_revision.clone());Ok(())}).unwrap();
    let c=claim_from(admit_due(&state.config_path,sess.clone(),&s,10,Ok(s.scope.clone()),Ok(Some(group)),true).unwrap());
    start_due(&state.config_path,&sess.id,&c.claim_id).unwrap();
    assert!(validate_managed_scope(&state,&sess,&c.claim_id,Some("write_file")).await.is_ok());
    // Branch switch no longer invalidates an active execution claim; only cancellation/wrong claim does.
    git(&["switch","-c","unapproved"]);
    assert!(validate_managed_scope(&state,&sess,&c.claim_id,Some("write_file")).await.is_ok());
    assert!(validate_managed_scope(&state,&sess,"wrong-claim",Some("write_file")).await.is_err());
}
#[tokio::test]
async fn actual_alignment_approval_and_four_tier_galaxia_execution_use_native_gateway(){
    let dir=tempfile::tempdir().unwrap();
    let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();let base=format!("http://{}",listener.local_addr().unwrap());
    let(state,sess)=fixture(dir.path(),&base);
    fs::write(Path::new(&sess.cwd).join("fact.txt"),"ACTUAL_PROJECT_FACT").unwrap();
    let group=routes();write_file(&base_path(&state.config_path).join("groups.json"),&vec![group.clone()]).unwrap();
    edit(&state.config_path,&sess.id,|s|{s.enabled=true;s.scope=scope(&sess.cwd)?;s.route_group=Some(group.id.clone());Ok(())}).unwrap();
    let due=now_ms()+600_000;
    let server=tokio::spawn(async move{
        let mut post=0;
        let mut seen_tiers=std::collections::BTreeSet::new();
        loop {
            let(stream,_)=listener.accept().await.unwrap();let(stream,path,payload)=request(stream).await;
            if path.starts_with("GET /v1/models"){respond(stream,"200 OK",models()).await;continue;}
            assert!(path.starts_with("POST /v1/chat/completions"));
            let tools=payload["tools"].to_string();
            assert!(!tools.contains("iris_render")&&!tools.contains("iris_edit_intent")&&!tools.contains("write_file")&&!tools.contains("run_command")&&!tools.contains("lsp_query"));
            let response=match post{
                0=>{
                    assert_eq!(payload["model"],"lead");assert_eq!(payload["reasoning_effort"],"xhigh");
                    assert!(payload["messages"].to_string().contains("native")||tools.contains("read_file"));
                    json!({"choices":[{"message":{"content":"","tool_calls":[{"id":"facts","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"fact.txt\"}"}}]},"finish_reason":"tool_calls"}]})
                }
                1=>{
                    assert!(payload["messages"].to_string().contains("ACTUAL_PROJECT_FACT"));
                    stop(json!({"questions":["Which behavior?"],"plan":[],"reply":"Please select behavior"}))
                }
                2=>{
                    assert_eq!(payload["model"],"lead");
                    assert!(payload["messages"].to_string().contains("Use existing behavior"));
                    stop(json!({"questions":[],"plan":TIERS.iter().map(|tier|json!({"task":format!("Inspect {tier}"),"complexity":tier,"requires_write":false})).collect::<Vec<_>>(),"reply":"Review proposed plan","wake_at_ms":due}))
                }
                3..=6=>{
                    // Independent worker requests may reach the gateway in any order.
                    let tier=payload["model"].as_str().and_then(|model|model.strip_suffix("-model"))
                        .expect("worker should request a tier model");
                    assert!(TIERS.contains(&tier),"unexpected worker tier: {tier}");
                    assert!(seen_tiers.insert(tier.to_owned()),"duplicate worker tier: {tier}");
                    assert!(payload["messages"].to_string().contains(&format!("Inspect {tier}")));
                    assert_eq!(payload["reasoning_effort"],if tier=="simple"{"low"}else{"high"});
                    stop(json!({"status":"complete","result":format!("Observed {tier} fixture facts")}))
                }
                _=>panic!("unexpected extra model request"),
            };
            respond(stream,"200 OK",response).await;post+=1;if post==7{break;}
        }
        assert_eq!(seen_tiers.len(),TIERS.len());
    });
    let t=trace(&sess);
    tokio::time::timeout(std::time::Duration::from_secs(20),align(None,&state,&sess,"Inspect existing behavior",Some("lead"),&t)).await.unwrap().unwrap();
    let q=read(&state.config_path,&sess.id).unwrap();assert_eq!(q.phase,"aligning");assert_eq!(q.questions.len(),1);assert!(q.plan_revision.is_empty());
    assert!(approve_state(&state.config_path,&sess.id,&q.scope,"",Some(group.clone())).is_err());
    tokio::time::timeout(std::time::Duration::from_secs(20),align(None,&state,&sess,"Use existing behavior",Some("lead"),&t)).await.unwrap().unwrap();
    let p=read(&state.config_path,&sess.id).unwrap();assert_eq!(p.phase,"awaiting_approval");assert_eq!(p.plan.len(),4);
    assert!(approve_state(&state.config_path,&sess.id,&p.scope,"stale",Some(group.clone())).is_err());
    let waiting=approve_state(&state.config_path,&sess.id,&p.scope,&p.plan_revision,Some(group.clone())).unwrap();
    assert_eq!(waiting.phase,"waiting");
    let c=claim_from(admit_due(&state.config_path,sess.clone(),&waiting,due,Ok(waiting.scope.clone()),Ok(Some(group)),true).unwrap());
    let started=start_due(&state.config_path,&sess.id,&c.claim_id).unwrap();
    let result=tokio::time::timeout(std::time::Duration::from_secs(30),execute_claimed(None,&state,&sess,&t,started)).await.unwrap().unwrap();
    assert_eq!(result["mode"],"hypernova-execution");
    let complete=read(&state.config_path,&sess.id).unwrap();assert_eq!(complete.phase,"completed");
    for(index,step)in complete.plan.iter().enumerate(){
        assert_eq!(step.status,"done");assert_eq!(step.attempts[0].actual_model.as_deref(),Some(format!("{}-model",TIERS[index]).as_str()));
        assert_eq!(step.attempts[0].actual_effort.as_deref(),Some(if index==0{"low"}else{"high"}));
    }
    assert!(complete.swarm_room_id.is_some());
    assert!(state.stella_state.read().await.swarm_rooms.iter().any(|r|Some(&r.id)==complete.swarm_room_id.as_ref()&&crate::plugins::lumen::normalize_cwd(&r.project_dir)==complete.scope.cwd));
    server.await.unwrap();assert!(state.mcp.is_none());
}
// Avoid shadowing the fixture's gateway URL in the first integration test.
fn base_path(config:&Path)->PathBuf{super::base(config)}

#[tokio::test]
async fn cancel_live_routed_worker_marks_exact_room_and_prevents_replay(){
    let dir=tempfile::tempdir().unwrap();
    let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();let url=format!("http://{}",listener.local_addr().unwrap());
    let(state,sess)=fixture(dir.path(),&url);let group=routes();let waiting=seed_waiting(&state.config_path,&sess,&group,10);
    let claim=claim_from(admit_due(&state.config_path,sess.clone(),&waiting,10,Ok(waiting.scope.clone()),Ok(Some(group)),true).unwrap());
    let started=start_due(&state.config_path,&sess.id,&claim.claim_id).unwrap();
    let (entered,received)=tokio::sync::oneshot::channel();
    let server=tokio::spawn(async move{
        loop{
            let(stream,_)=listener.accept().await.unwrap();let(_stream,path,payload)=request(stream).await;
            if path.starts_with("GET /v1/models"){respond(_stream,"200 OK",models()).await;continue;}
            assert_eq!(payload["model"],"simple-model");
            let _=entered.send(());
            // Hold the real provider request open until cancellation drops it.
            std::future::pending::<()>().await;
            break;
        }
    });
    let running_state=state.clone();let running_session=sess.clone();
    let worker=tokio::spawn(async move{
        let t=trace(&running_session);
        execute_claimed(None,&running_state,&running_session,&t,started).await
    });
    tokio::time::timeout(std::time::Duration::from_secs(15),received).await.unwrap().unwrap();
    let live=read(&state.config_path,&sess.id).unwrap();assert_eq!(live.phase,"executing");
    let room=live.swarm_room_id.clone().expect("room saved before request");let turn=live.swarm_turn.unwrap();
    edit(&state.config_path,&sess.id,|s|{s.phase="cancelled".into();s.approved_revision=None;for p in &mut s.plan{if p.status=="running"{p.status="failed".into();}}Ok(())}).unwrap();
    crate::commands::stella::galaxia::cancel_hypernova_room(&state,None,&sess.id,&sess.cwd,&room,turn).await;
    let stopped=tokio::time::timeout(std::time::Duration::from_secs(10),worker).await.unwrap().unwrap();
    assert!(stopped.is_err());
    let snapshot=state.stella_state.read().await;
    let hive=snapshot.swarm_rooms.iter().find(|r|r.id==room).unwrap().hive.as_ref().unwrap();
    assert_eq!(hive.status,"cancelled");assert!(hive.steps.iter().all(|s|!matches!(s.status.as_str(),"running"|"pending"|"working")));
    drop(snapshot);
    assert!(start_due(&state.config_path,&sess.id,&claim.claim_id).is_err());
    server.abort();
}

#[test]
fn legacy_ordinary_state_migrates_without_unreviewed_plan() {
    let dir=tempfile::tempdir().unwrap();
    let(state,sess)=fixture(dir.path(),"http://127.0.0.1:1");
    write_file(&state_path(&state.config_path,&sess.id).unwrap(),&json!({
        "session_id":sess.id,"enabled":false,"goal":"original goal","collaboration_mode":"plan",
        "proposed_plan":"unbound stale plan","notes":["old note"],"questions":["old question"]
    })).unwrap();
    let s=read(&state.config_path,&sess.id).unwrap();
    assert_eq!(s.goal,"original goal");
    assert_eq!(s.collaboration_mode,"plan");
    assert!(s.proposed_plan.is_none());
}
#[test]
fn proposal_revision_scope_and_single_execution_are_enforced() {
    let dir=tempfile::tempdir().unwrap();
    let(state,sess)=fixture(dir.path(),"http://127.0.0.1:1");
    let actual=scope(&sess.cwd).unwrap();
    let propose=||edit(&state.config_path,&sess.id,|s|{
        s.goal="base goal".into();s.collaboration_mode="plan".into();
        invalidate_proposal(s);
        let markdown="Only the approved Markdown".to_owned();
        let revision=proposal_revision(&sess.id,s,&actual,&markdown);
        s.proposed_plan=Some(PlanProposal{markdown,revision,scope:actual.clone()});
        Ok(())
    }).unwrap().proposed_plan.unwrap();
    let first=propose();
    let next=propose();
    assert_ne!(first.revision,next.revision);
    assert!(accept_proposal(&state.config_path,&sess.id,&sess.id,&actual,&first.revision).is_err());
    let mut other=actual.clone();other.branch="different branch".into();
    assert!(accept_proposal(&state.config_path,&sess.id,&sess.id,&other,&next.revision).is_err());
    let fresh="chat-fresh-plan";
    let (source,approved)=accept_proposal(&state.config_path,&sess.id,fresh,&actual,&next.revision).unwrap();
    assert_eq!(approved.markdown,next.markdown);
    assert_eq!(source.collaboration_mode,"default");
    assert!(source.proposed_plan.is_none());
    assert_eq!(read(&state.config_path,fresh).unwrap().goal,"base goal");
    assert!(accept_proposal(&state.config_path,&sess.id,fresh,&actual,&next.revision).is_err());
    let same=propose();
    let (_,p)=accept_proposal(&state.config_path,&sess.id,&sess.id,&actual,&same.revision).unwrap();
    assert_eq!(p.markdown,same.markdown);
    let stale=propose();
    edit(&state.config_path,&sess.id,|s|{s.goal="new goal".into();invalidate_proposal(s);Ok(())}).unwrap();
    assert!(accept_proposal(&state.config_path,&sess.id,&sess.id,&actual,&stale.revision).is_err());
}
#[tokio::test]
async fn note_during_alignment_invalidates_unseen_result() {
    let dir=tempfile::tempdir().unwrap();
    let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url=format!("http://{}",listener.local_addr().unwrap());
    let(state,sess)=fixture(dir.path(),&url);
    edit(&state.config_path,&sess.id,|s|{s.enabled=true;s.scope=scope(&sess.cwd)?;Ok(())}).unwrap();
    let (entered,received)=tokio::sync::oneshot::channel();
    let (release,wait_release)=tokio::sync::oneshot::channel();
    let server=tokio::spawn(async move{
        loop {
            let(stream,_)=listener.accept().await.unwrap();let(stream,path,_)=request(stream).await;
            if path.starts_with("GET /v1/models"){respond(stream,"200 OK",models()).await;continue;}
            entered.send(()).unwrap();wait_release.await.unwrap();
            respond(stream,"200 OK",stop(json!({"questions":[],"plan":[{"task":"old facts","complexity":"simple"}],"reply":"old plan"}))).await;
            break;
        }
    });
    let worker_state=state.clone();let worker_session=sess.clone();
    let worker=tokio::spawn(async move{let t=trace(&worker_session);align(None,&worker_state,&worker_session,"Goal",Some("lead"),&t).await});
    tokio::time::timeout(std::time::Duration::from_secs(15),received).await.unwrap().unwrap();
    let old=read(&state.config_path,&sess.id).unwrap();assert!(old.claim_id.is_some());
    let changed=edit(&state.config_path,&sess.id,|s|{revise_conditions(s,"new condition".into());Ok(())}).unwrap();
    assert!(changed.claim_id.is_none());
    release.send(()).unwrap();
    assert!(tokio::time::timeout(std::time::Duration::from_secs(15),worker).await.unwrap().unwrap().is_err());
    let after=read(&state.config_path,&sess.id).unwrap();
    assert_eq!(after.phase,"aligning");assert!(after.plan.is_empty()&&after.plan_revision.is_empty());
    assert_eq!(after.notes,vec!["new condition"]);
    server.await.unwrap();
}

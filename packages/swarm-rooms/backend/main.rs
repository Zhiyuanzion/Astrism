//! Project chats run independently of Stella and Galaxia.
mod rooms;
mod tools;
use astrism_collaboration::{agents::{self, agent_name, Catalog}, rooms::*, store::{edit_state,update_state}, *};
use astrism_runtime::{emit,host_stream,Reply};
use rooms::*;
use serde_json::{json,Value};
use std::{collections::{HashMap, HashSet},sync::{Arc, LazyLock, Weak}, time::Duration};
use tokio::{sync::Mutex, task::JoinSet};

const GALAXIA_MAX_HOP: u8 = 2;
static GALAXIA_LOCKS: LazyLock<Mutex<HashMap<String, Weak<Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[tokio::main]
async fn main() {
    astrism_runtime::run(handle).await;
}

async fn handle(method:String,mut request:Value)->Reply {
    if method=="initialize" {
        initialize(&request)?;
        return Ok(Value::Null);
    }
    let store=state()?;
    if method=="activate" {
        static ACTIVATED:tokio::sync::OnceCell<()>=tokio::sync::OnceCell::const_new();
        ACTIVATED.get_or_try_init(||async {
            if store.desktop {
            edit_state(store,|s| {
                for room in s.swarm_rooms.iter_mut().filter(|r|r.hive.is_none()) {
                    for member in &mut room.members {
                        if member.status=="working" {member.status="waiting".into();}
                    }
                }
                Ok(())
            }).await?;
        }
            Ok::<(),String>(())
        }).await?;
        return Ok(Value::Null);
    }
    match method.as_str() {
        "service"=>match request["service"].as_str().unwrap_or("") {
            "collaboration.snapshot"=>snapshot(store,&request["params"]),
            "rooms.status"=>{
                let held=responder_status_keys().await;
                let observed=now_ms();
                let rows=store.read()?.swarm_rooms.iter().filter(|r|r.hive.is_none()).flat_map(|r|
                    room_rows(r,&HashMap::new(),&held,observed)).collect::<Vec<_>>();
                Ok(Value::Array(rows))
            }
            "rooms.create"=> {
                Catalog::load().await?;
                mission_room(store,&request["params"]).await
            }
            _=>Err("未知群聊服务".into())
        }
        "command"=> {
            let command=request["command"].as_str().ok_or("缺少命令")?;
            if matches!(command, "galaxia_create_room"|"galaxia_add_member"|"galaxia_post_message"|"galaxia_proactive_ping"|"galaxia_remove_member") {
                Catalog::load().await?;
            }
            let p=&request["params"];
            match command {
        "stella_load_state" => reply(store.read()?),
        "galaxia_create_room" => reply(galaxia_create_room(store,arg(p,"title")?,arg(p,"members")?,arg(p,"memberModels")?,arg(p,"projectDir")?,arg(p,"memberSpecs")?,arg(p,"goal")?).await?),
        "galaxia_delete_room" => reply(galaxia_delete_room(store,arg(p,"roomId")?).await?),
        "galaxia_add_member" => reply(galaxia_add_member(store,arg(p,"roomId")?,arg(p,"agentType")?,arg(p,"role")?,arg(p,"model")?,arg(p,"displayName")?,arg(p,"avatar")?,arg(p,"reasoningEffort")?).await?),
        "galaxia_update_member" => reply(galaxia_update_member(store,arg(p,"roomId")?,arg(p,"memberId")?,arg(p,"displayName")?,arg(p,"role")?,arg(p,"avatar")?).await?),
        "galaxia_remove_member" => reply(galaxia_remove_member(store,arg(p,"roomId")?,arg(p,"agentType")?).await?),
        "galaxia_set_member_model" => reply(galaxia_set_member_model(store,arg(p,"roomId")?,arg(p,"agentType")?,arg(p,"model")?).await?),
        "galaxia_set_member_reasoning" => reply(galaxia_set_member_reasoning(store,arg(p,"roomId")?,arg(p,"agentType")?,arg(p,"reasoningEffort")?).await?),
        "galaxia_toggle_relay" => reply(galaxia_toggle_relay(store,arg(p,"roomId")?,arg(p,"enabled")?).await?),
        "galaxia_set_project_dir" => reply(galaxia_set_project_dir(store,arg(p,"roomId")?,arg(p,"projectDir")?).await?),
        "galaxia_set_goal" => reply(galaxia_set_goal(store,arg(p,"roomId")?,arg(p,"goal")?).await?),
        "galaxia_clear_room" => reply(galaxia_clear_room(store,arg(p,"roomId")?).await?),
        "galaxia_post_message" => reply(galaxia_post_message(store,arg(p,"roomId")?,arg(p,"content")?,arg(p,"liveContext")?,arg(p,"irisFeature")?).await?),
        "galaxia_proactive_ping" => reply(galaxia_proactive_ping(store,arg(p,"roomId")?,arg(p,"agentType")?,arg(p,"liveContext")?).await?),
                _=>Err("未知群聊命令".into())
            }
        }
        "tool"=> {
            let cwd=opt_str(&request["context"],"cwd").ok_or("当前会话没有选定项目")?;
            let mut args=request["arguments"].take();
            args.as_object_mut().ok_or("工具参数须为对象")?.insert("cwd".into(),json!(cwd));
            match request["name"].as_str().unwrap_or("") {
                "group_chat_list"=>tools::list_groups(store,args).await,
                "group_chat_inspect"=>tools::inspect_group(store,args).await,
                "group_chat_create"=>{Catalog::load().await?;tools::create_group(store,args).await},
                "group_chat_send"=>{Catalog::load().await?;tools::send_group(store,args).await},
                _=>Err("未知群聊工具".into())
            }
        }
        _=>Err("未知群聊请求".into())
    }
}

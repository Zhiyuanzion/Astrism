//! Autonomous collaboration, independent of the desktop and the rooms plugin.
mod coordinator;
mod tools;
use astrism_collaboration::{agents::{self,Catalog}, rooms::*, store::{edit_state,update_state}, *};
use astrism_runtime::Reply;
use coordinator::*;
use serde_json::{json,Value};
use std::{collections::{HashMap,HashSet},path::Path,sync::{Arc,LazyLock},time::Duration};
use tokio::sync::Mutex;

#[tokio::main]
async fn main(){astrism_runtime::run(handle).await;}

async fn handle(method:String,request:Value)->Reply {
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
                for room in s.swarm_rooms.iter_mut().filter(|r|r.hive.is_some()) {
                    interrupt(room);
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
        "command"=>{
            let p=&request["params"];
            match request["command"].as_str().ok_or("缺少命令")? {
        "stella_load_state" => reply(store.read()?),
        "hive_start" => reply(hive_start(store,arg(p,"goal")?,arg(p,"cwd")?,arg(p,"project_dir")?,arg(p,"request_id")?,arg(p,"mode")?,arg(p,"dispersion_mode")?,arg(p,"members")?,arg(p,"lead_agent")?,arg(p,"lead_model")?,arg(p,"lead_thinking")?,arg(p,"max_turns")?,arg(p,"max_concurrency")?,arg(p,"source_session")?,arg(p,"source_title")?,arg(p,"parent_session_id")?,arg(p,"origin")?).await?),
        "hive_message" => reply(hive_message(store,arg(p,"room_id")?,arg(p,"content")?,arg(p,"action")?,arg(p,"request_id")?,arg(p,"target")?).await?),
        "galaxia_set_dispersion_mode" => reply(galaxia_set_dispersion_mode(store,arg(p,"room_id")?,arg(p,"mode")?).await?),
        "galaxia_confirm_dispersion" => reply(galaxia_confirm_dispersion(store,arg(p,"room_id")?,arg(p,"project_dir")?,arg(p,"plan_id")?,arg(p,"tasks")?).await?),
        "galaxia_reject_dispersion" => reply(galaxia_reject_dispersion(store,arg(p,"room_id")?,arg(p,"project_dir")?,arg(p,"plan_id")?,arg(p,"reason")?).await?),
                _=>Err("未知 Galaxia 命令".into())
            }
        }
        "service"=>match request["service"].as_str().unwrap_or("") {
            "collaboration.snapshot"=>snapshot(store,&request["params"]),
            "galaxia.status"=>{
                let active=active_status_snapshot().await;
                let observed=now_ms();
                let rows=store.read()?.swarm_rooms.iter().filter(|r|r.hive.is_some()).flat_map(|r|
                    room_rows(r,&active,&HashSet::new(),observed)).collect::<Vec<_>>();
                Ok(Value::Array(rows))
            }
            _=>Err("未知 Galaxia 服务".into())
        }
        "tool"=>tools::dispatch(store,request).await,
        _=>Err("未知 Galaxia 请求".into())
    }
}

use super::*;

pub fn parse_swarm_mentions(text: &str, members: &[SwarmMember]) -> Vec<String> {
    let mention_char = |ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '-');
    let mut mentions = Vec::new();
    let mut seen = HashSet::new();
    let names: Vec<_> = members
        .iter()
        .map(|member| member.display_name.to_lowercase())
        .collect();
    let ids: Vec<_> = members
        .iter()
        .map(|member| member.effective_id().to_lowercase())
        .collect();
    for after_at in text.split('@').skip(1) {
        let after_at = after_at.to_lowercase();
        let tail = after_at.strip_prefix("custom:").unwrap_or(&after_at);
        let tail_end = tail.find(|ch| !mention_char(ch)).unwrap_or(tail.len());
        let token = &after_at[..after_at.len() - tail.len() + tail_end];
        let all = matches!(token, "all" | "全体");
        let matched_name = names
            .iter()
            .filter(|name| {
                !name.is_empty()
                    && after_at
                        .strip_prefix(name.as_str())
                        .is_some_and(|rest| !rest.starts_with(mention_char))
            })
            .max_by_key(|name| name.len());
        let token = matched_name
            .filter(|name| name.len() > token.len())
            .map_or(token, String::as_str);
        if all {
            for (member, id_lower) in members.iter().zip(&ids) {
                if seen.insert(id_lower.clone()) {
                    mentions.push(member.effective_id().to_string());
                }
            }
            continue;
        }
        if token.is_empty() {
            continue;
        }
        // 1. Prefer exact display_name match (supports distinguishing duplicate agent types).
        let mut matched_direct = false;
        for ((member, name), id_lower) in members.iter().zip(&names).zip(&ids) {
            if token == name {
                matched_direct = true;
                if seen.insert(id_lower.clone()) {
                    mentions.push(member.effective_id().to_string());
                }
            }
        }
        if matched_direct {
            continue;
        }
        // 2. Exact member_id match (e.g. @codex-2).
        for (member, id_lower) in members.iter().zip(&ids) {
            if token == id_lower || id_lower.strip_prefix("custom:") == Some(token) {
                matched_direct = true;
                if seen.insert(id_lower.clone()) {
                    mentions.push(member.effective_id().to_string());
                }
            }
        }
        // 3. Fallback to agent_type / canonical alias (e.g. @codex, @cc, @agy).
        // Also covers duplicated agent types: @codex must reach both codex and codex-2.
        let token_spec = crate::plugins::agents::spec_for(token);
        for (member, id_lower) in members.iter().zip(&ids) {
            let key = member.agent_type.to_lowercase();
            let is_alias = if let Some(spec) = token_spec {
                crate::plugins::agents::canonical_key(&key) == Some(spec.agent_key)
                    || (spec.agent_key.len() > 2 && key.contains(spec.agent_key))
                    || (spec.dispatch_key.len() > 2 && key.contains(spec.dispatch_key))
            } else {
                key == token || key.strip_prefix("custom:") == Some(token)
            };
            if is_alias && seen.insert(id_lower.clone()) {
                mentions.push(member.effective_id().to_string());
            }
        }
    }
    mentions
}

fn unique_member_id(existing: &[SwarmMember], agent_type: &str) -> String {
    let taken = |cand: &str| {
        existing
            .iter()
            .any(|m| m.effective_id().eq_ignore_ascii_case(cand))
    };
    if !taken(agent_type) {
        return agent_type.to_string();
    }
    let mut n = 2usize;
    loop {
        let cand = format!("{agent_type}-{n}");
        if !taken(&cand) {
            return cand;
        }
        n += 1;
    }
}

fn unique_display_name(existing: &[SwarmMember], base: &str) -> String {
    let taken = |cand: &str| {
        existing
            .iter()
            .any(|m| m.display_name.eq_ignore_ascii_case(cand))
    };
    if !taken(base) {
        return base.to_string();
    }
    let mut n = 2usize;
    loop {
        let cand = format!("{base} {n}");
        if !taken(&cand) {
            return cand;
        }
        n += 1;
    }
}

pub(super) fn build_swarm_member(
    existing: &[SwarmMember],
    spec: &SwarmMemberSpec,
) -> Result<SwarmMember, String> {
    let agent_type = agent_name(&spec.agent_type);
    if agent_type.is_empty() {
        return Err("成员类型不能为空".to_string());
    }
    let (default_name, default_role) = crate::plugins::agents::spec_for(&agent_type)
        .map(|s| (s.full_name, s.default_swarm_role))
        .unwrap_or((agent_type.as_str(), "群聊协作"));
    let id = unique_member_id(existing, &agent_type);
    let display_name = spec
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| unique_display_name(existing, default_name));
    let role = spec
        .role
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_role)
        .to_string();
    let avatar = spec
        .avatar
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let model = spec
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let reasoning_effort = spec
        .reasoning_effort
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Ok(SwarmMember {
        id,
        agent_type,
        display_name,
        role,
        avatar,
        model,
        reasoning_effort,
        ..SwarmMember::default()
    })
}

pub(super) fn new_swarm_member(
    agent_type: &str,
    role: Option<&str>,
    model: Option<&str>,
) -> Result<SwarmMember, String> {
    build_swarm_member(
        &[],
        &SwarmMemberSpec {
            agent_type: agent_type.to_string(),
            role: role.map(str::to_string),
            model: model.map(str::to_string),
            ..SwarmMemberSpec::default()
        },
    )
}

pub(super) fn swarm_room_mut<'a>(nexus: &'a mut NexusState, id: &str) -> Result<&'a mut SwarmRoom, String> {
    nexus.swarm_rooms
        .iter_mut()
        .find(|room| room.id == id)
        .ok_or_else(|| "找不到 Swarm 群聊".to_string())
}

async fn edit_swarm_room(
    state: &AppState,
    id: &str,
    edit: impl FnOnce(&mut SwarmRoom) -> Result<(), String>,
) -> Result<NexusState, String> {
    edit_state(state, |nexus| {
        let room = swarm_room_mut(nexus, id)?;
        galaxia::require_regular(room)?;
        edit(room)?;
        room.updated_at_ms = now_ms();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_create_room(
    state: State<'_, AppState>,
    title: String,
    members: Option<Vec<String>>,
    member_models: Option<HashMap<String, String>>,
    project_dir: Option<String>,
    member_specs: Option<Vec<SwarmMemberSpec>>,
    goal: Option<String>,
) -> Result<NexusState, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("群聊名称不能为空".to_string());
    }
    let project_dir = project_dir.unwrap_or_default().trim().to_string();
    let goal = goal.unwrap_or_default().trim().to_string();
    let models_map = member_models.unwrap_or_default();
    let mut built_members: Vec<SwarmMember> = Vec::new();
    if let Some(specs) = member_specs.filter(|v| !v.is_empty()) {
        for spec in &specs {
            let m = build_swarm_member(&built_members, spec)?;
            built_members.push(m);
        }
    } else {
        for key in members.unwrap_or_default() {
            let norm = agent_name(&key);
            let model = models_map
                .get(&key)
                .or_else(|| models_map.get(&norm))
                .cloned();
            let m = build_swarm_member(
                &built_members,
                &SwarmMemberSpec {
                    agent_type: key,
                    model,
                    ..SwarmMemberSpec::default()
                },
            )?;
            built_members.push(m);
        }
    }
    let now = now_ms();
    edit_state(&state, |nexus| {
        nexus.swarm_rooms.insert(
            0,
            SwarmRoom {
                id: nexus_id(),
                title: title.to_string(),
                goal,
                project_dir,
                members: built_members,
                created_at_ms: now,
                updated_at_ms: now,
                ..SwarmRoom::default()
            },
        );
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_delete_room(
    state: State<'_, AppState>,
    room_id: String,
) -> Result<NexusState, String> {
    edit_state(&state, |nexus| {
        if nexus.swarm_rooms.iter().any(|r| r.id == room_id && galaxia::busy(r)) {
            return Err("蜂巢正在运行，暂不能删除".into());
        }
        nexus.swarm_rooms.retain(|room| room.id != room_id);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_add_member(
    state: State<'_, AppState>,
    room_id: String,
    agent_type: String,
    role: Option<String>,
    model: Option<String>,
    display_name: Option<String>,
    avatar: Option<String>,
    reasoning_effort: Option<String>,
) -> Result<NexusState, String> {
    let spec = SwarmMemberSpec {
        agent_type,
        display_name,
        role,
        avatar,
        model,
        reasoning_effort,
    };
    edit_swarm_room(&state, &room_id, |room| {
        let member = build_swarm_member(&room.members, &spec)?;
        room.members.push(member);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_update_member(
    state: State<'_, AppState>,
    room_id: String,
    member_id: String,
    display_name: Option<String>,
    role: Option<String>,
    avatar: Option<String>,
) -> Result<NexusState, String> {
    edit_swarm_room(&state, &room_id, |room| {
        let member = swarm_member_mut(room, &member_id)?;
        if let Some(name) = display_name {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                member.display_name = trimmed.to_string();
            }
        }
        if let Some(next_role) = role {
            let trimmed = next_role.trim();
            if !trimmed.is_empty() {
                member.role = trimmed.to_string();
            }
        }
        if let Some(next_avatar) = avatar {
            let trimmed = next_avatar.trim();
            member.avatar = (!trimmed.is_empty()).then(|| trimmed.to_string());
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_remove_member(
    state: State<'_, AppState>,
    room_id: String,
    agent_type: String,
) -> Result<NexusState, String> {
    let key = agent_type.trim().to_string();
    let norm = agent_name(&key);
    edit_swarm_room(&state, &room_id, |room| {
        if let Some(pos) = room
            .members
            .iter()
            .position(|m| m.effective_id().eq_ignore_ascii_case(&key))
            .or_else(|| {
                room.members
                    .iter()
                    .position(|m| m.agent_type.eq_ignore_ascii_case(&norm))
            })
        {
            room.members.remove(pos);
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_set_member_model(
    state: State<'_, AppState>,
    room_id: String,
    agent_type: String,
    model: Option<String>,
) -> Result<NexusState, String> {
    let clean_model = model
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty());
    edit_swarm_room(&state, &room_id, |room| {
        let member = swarm_member_mut(room, &agent_type)?;
        member.model = clean_model;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_set_member_reasoning(
    state: State<'_, AppState>,
    room_id: String,
    agent_type: String,
    reasoning_effort: Option<String>,
) -> Result<NexusState, String> {
    let clean_effort = reasoning_effort
        .map(|e| e.trim().to_string())
        .filter(|e| !e.is_empty());
    edit_swarm_room(&state, &room_id, |room| {
        let member = swarm_member_mut(room, &agent_type)?;
        member.reasoning_effort = clean_effort;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_toggle_relay(
    state: State<'_, AppState>,
    room_id: String,
    enabled: bool,
) -> Result<NexusState, String> {
    edit_swarm_room(&state, &room_id, |room| {
        room.relay_enabled = enabled;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_set_project_dir(
    state: State<'_, AppState>,
    room_id: String,
    project_dir: String,
) -> Result<NexusState, String> {
    let clean_dir = project_dir.trim().to_string();
    edit_swarm_room(&state, &room_id, |room| {
        room.project_dir = clean_dir;
        for member in &mut room.members {
            member.agent_session_id = None;
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_set_goal(
    state: State<'_, AppState>,
    room_id: String,
    goal: String,
) -> Result<NexusState, String> {
    let clean_goal = goal.trim().to_string();
    edit_swarm_room(&state, &room_id, |room| {
        room.goal = clean_goal;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swarm_clear_room(
    state: State<'_, AppState>,
    room_id: String,
) -> Result<NexusState, String> {
    edit_swarm_room(&state, &room_id, |room| {
        room.messages.clear();
        for member in &mut room.members {
            member.agent_session_id = None;
            if member.status == "working" {
                member.status = "waiting".to_string();
            }
        }
        Ok(())
    })
    .await
}

fn swarm_member_ref<'a>(room: &'a SwarmRoom, key: &str) -> Option<&'a SwarmMember> {
    let key = key.trim();
    let norm = agent_name(key);
    room.members
        .iter()
        .find(|m| m.effective_id().eq_ignore_ascii_case(key))
        .or_else(|| {
            room.members
                .iter()
                .find(|m| m.agent_type.eq_ignore_ascii_case(&norm))
        })
}

fn swarm_member_mut<'a>(
    room: &'a mut SwarmRoom,
    key: &str,
) -> Result<&'a mut SwarmMember, String> {
    let key_trim = key.trim();
    let norm = agent_name(key_trim);
    let pos = room
        .members
        .iter()
        .position(|m| m.effective_id().eq_ignore_ascii_case(key_trim))
        .or_else(|| {
            room.members
                .iter()
                .position(|m| m.agent_type.eq_ignore_ascii_case(&norm))
        })
        .ok_or_else(|| format!("Swarm 群聊中找不到成员 {key_trim}"))?;
    Ok(&mut room.members[pos])
}

pub(super) fn swarm_prompt(
    room: &SwarmRoom,
    trigger: &SwarmMessage,
    speaker: &str,
    role: &str,
    live_context: &str,
    proactive_ping: bool,
) -> String {
    let roster = room
        .members
        .iter()
        .map(|member| {
            let model_note = member
                .model
                .as_deref()
                .map(|m| format!(" · 模型 `{m}`"))
                .unwrap_or_default();
            format!(
                "- {} (@{} · {}{})：{}",
                member.display_name,
                member.display_name,
                member.agent_type,
                model_note,
                member.role,
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let recent = &room.messages[room.messages.len().saturating_sub(12)..];
    let board = recent
        .iter()
        .map(|message| {
            format!(
                "{}：{}",
                message.sender_name,
                excerpt(&message.content, 2000)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let ping = if proactive_ping {
        "\n这是主动发言请求。请查看最新群聊看板上下文，主动贡献一条简洁进度、见解或具体下一步。\n"
    } else {
        ""
    };
    let dir_note = if room.project_dir.trim().is_empty() {
        "未指定（使用默认工作区）".to_string()
    } else {
        room.project_dir.trim().to_string()
    };
    let goal_note = if room.goal.trim().is_empty() {
        String::new()
    } else {
        format!("\n群聊总目标：{}", room.goal.trim())
    };
    let mut type_counts: HashMap<String, usize> = HashMap::new();
    for m in &room.members {
        *type_counts.entry(m.agent_type.to_lowercase()).or_insert(0) += 1;
    }
    let mention_hints = if room.members.is_empty() {
        "`@agent`".to_string()
    } else {
        room.members
            .iter()
            .map(|m| {
                let dup = type_counts
                    .get(&m.agent_type.to_lowercase())
                    .copied()
                    .unwrap_or(0)
                    > 1;
                let handle = m.agent_type.strip_prefix("custom:").unwrap_or(&m.agent_type);
                if dup {
                    format!("`@{}`", m.display_name)
                } else {
                    format!("`@{handle}`")
                }
            })
            .collect::<Vec<_>>()
            .join(" / ")
    };
    format!(
        "你是 {speaker}，负责{role}。你在 Swarm 多 Agent 群聊「{}」中协同工作。各成员拥有独立对话上下文，成员间仅共享项目文件夹（{}）与群内消息板。用简洁中文回复；如需其他群成员接力，请在回复中使用 {mention_hints} 点名。{goal_note}\n\n群聊成员与模型配置\n{roster}\n\n最近看板消息\n{board}\n\n实时上下文\n{live_context}\n{ping}\n请回应触发本轮的看板消息\n{}：{}",
        room.title,
        dir_note,
        trigger.sender_name,
        trigger.content,
    )
}

#[derive(Clone)]
pub(super) struct SwarmChain {
    pub(super) app: AppHandle,
    pub(super) room_id: String,
    pub(super) anchor_id: String,
    pub(super) trigger_id: String,
    pub(super) live_context: String,
}

struct SwarmRelay {
    trigger_id: String,
    targets: Vec<String>,
}

impl SwarmChain {
    fn room<'a>(&self, nexus: &'a NexusState) -> Option<&'a SwarmRoom> {
        nexus.swarm_rooms.iter().find(|room| {
            room.id == self.room_id
                && room
                    .messages
                    .iter()
                    .any(|message| message.id == self.anchor_id)
        })
    }

    pub(super) fn is_active(&self, nexus: &NexusState, member_key: Option<&str>) -> bool {
        self.room(nexus).is_some_and(|room| {
            member_key.is_none_or(|key| {
                swarm_member_ref(room, key).is_some_and(|member| member.status == "working")
            })
        })
    }

    async fn responder_lock(room_id: &str, member_key: Option<&str>) -> Arc<Mutex<()>> {
        let responder = member_key.map_or_else(
            || "chief".to_string(),
            |key| format!("member/{}", key.to_lowercase()),
        );
        keyed_lock(&SWARM_LOCKS, format!("{room_id}/{responder}")).await
    }

    async fn respond(
        &self,
        member_key: Option<String>,
        hop: u8,
    ) -> Result<Option<SwarmRelay>, String> {
        let _turn = Self::responder_lock(&self.room_id, member_key.as_deref())
            .await
            .lock_owned()
            .await;
        let state = self.app.state::<AppState>();
        let (snapshot, claimed) = update_state(&state, |nexus| {
            let Some(room) = self.room(nexus) else {
                return Ok(false);
            };
            if hop > 0 && !room.relay_enabled {
                return Ok(false);
            }
            if let Some(key) = &member_key {
                let room = swarm_room_mut(nexus, &self.room_id)?;
                let Ok(member) = swarm_member_mut(room, key) else {
                    return Ok(false);
                };
                member.status = "working".to_string();
            }
            Ok(true)
        })
        .await?;
        if !claimed {
            return Ok(None);
        }
        emit_update(&self.app, &state).await;
        self.reply(&snapshot, member_key, hop, false).await
    }

    async fn reply(
        &self,
        snapshot: &NexusState,
        member_key: Option<String>,
        hop: u8,
        proactive_ping: bool,
    ) -> Result<Option<SwarmRelay>, String> {
        let Some(room) = self.room(snapshot) else {
            return Ok(None);
        };
        let Some((trigger_idx, trigger)) = room
            .messages
            .iter()
            .enumerate()
            .find(|(_, message)| message.id == self.trigger_id)
        else {
            return Ok(None);
        };
        let member = member_key
            .as_deref()
            .and_then(|key| swarm_member_ref(room, key));
        let state = self.app.state::<AppState>();
        let trigger_ref = galaxia::message_ref_label(trigger, Some(trigger_idx))
            .unwrap_or_else(|| trigger.id.clone());
        let sender_type = if member.is_some() { "agent" } else { "chief" };
        let sender_name = member
            .map(|m| m.display_name.as_str())
            .unwrap_or(snapshot.chief_name.as_str());
        let msg_agent_type = member.map(|m| m.agent_type.clone());
        let msg_member_id = member.map(|m| m.effective_id().to_string());
        let responder = msg_member_id.as_deref().unwrap_or("stella");
        let role = member.map_or("群聊协调（可直接 @ 成员分工）", |m| {
            m.role.as_str()
        });
        let prompt = swarm_prompt(
            room,
            trigger,
            sender_name,
            role,
            &self.live_context,
            proactive_ping,
        );
        let events = PromptEvents::Swarm {
            chain: self.clone(),
            member_id: msg_member_id.clone(),
            agent_type: msg_agent_type.clone(),
            sender_name: sender_name.to_string(),
        };
        let execute = async |prompt: &str| -> Result<(String, Option<String>), String> {
            if let Some(member) = member {
                let working_dir =
                    (!room.project_dir.trim().is_empty()).then_some(room.project_dir.trim());
                let agent_session_id = agent_turn_session_id_for_room(&self.room_id, responder);
                let session = member
                    .agent_session_id
                    .as_deref()
                    .unwrap_or(&agent_session_id);
                let reply = agent_turn_reply(
                    &state,
                    &member.agent_type,
                    working_dir,
                    Some(session),
                    member.model.as_deref(),
                    member.reasoning_effort.as_deref(),
                    false,
                    prompt,
                    AGENT_TURN_TIMEOUT_SECS,
                    Some(events.clone()),
                )
                .await?;
                Ok((reply.reply, reply.agent_session_id))
            } else {
                let reply = plugins::chat(
                    &state,
                    &snapshot.brain_model,
                    snapshot.brain_reasoning_effort.as_deref(),
                    vec![json!({ "role": "user", "content": prompt })],
                    &events,
                )
                .await;
                reply.map(|content| (content.trim().to_string(), None))
            }
        };
        let empty_reply = |result: &Result<(String, Option<String>), String>| match result {
            Ok((content, _)) => galaxia::EmptyTurnNudgeTracker::is_output_empty(content),
            Err(err) => {
                (err.contains("未返回") && err.ends_with("正文"))
                    || member.is_some_and(|m| {
                        err == &format!("{} 未完成回复。请检查模型和连接，或稍后重试", m.agent_type)
                    })
            }
        };
        let mut reply = execute(&prompt).await;
        let mut tracker = galaxia::EmptyTurnNudgeTracker::default();
        if empty_reply(&reply) && tracker.should_nudge(&format!("{responder}/{trigger_ref}"), "") {
            let (_, posted) = update_state(&state, |nexus| {
                if !self.is_active(nexus, member_key.as_deref()) {
                    return Ok(false);
                }
                let room = swarm_room_mut(nexus, &self.room_id)?;
                if room.messages.iter().any(|msg| {
                    msg.kind == "nudge"
                        && msg.refs.contains(&trigger_ref)
                        && msg.member_id.as_deref().map_or_else(
                            || msg.mentions.iter().any(|target| target == responder),
                            |id| Some(id) == msg_member_id.as_deref(),
                        )
                }) {
                    return Ok(false);
                }
                let now = now_ms();
                galaxia::push_room_message(
                    room,
                    SwarmMessage {
                        id: nexus_id(),
                        sender_name: "调度".into(),
                        member_id: msg_member_id.clone(),
                        content: format!(
                            "{sender_name} 上一轮没有返回可用输出，已请求补充产出或说明阻塞。"
                        ),
                        mentions: vec![responder.to_string()],
                        kind: "nudge".into(),
                        refs: vec![trigger_ref.clone()],
                        timestamp_ms: now,
                        ..SwarmMessage::default()
                    },
                );
                room.updated_at_ms = now;
                Ok(true)
            })
            .await?;
            if posted {
                emit_update(&self.app, &state).await;
                let nudged_prompt = galaxia::build_empty_turn_nudge_prompt(&prompt, sender_name);
                reply = execute(&nudged_prompt).await;
                if empty_reply(&reply) {
                    reply = Err("重试后仍未收到有效输出".into());
                }
            } else {
                reply = Err("未收到有效输出".into());
            }
        }

        let (_, relays) = update_state(&state, |nexus| {
            if !self.is_active(nexus, member_key.as_deref()) {
                return Ok(None);
            }
            let room = swarm_room_mut(nexus, &self.room_id)?;
            let bound_session_id = reply
                .as_ref()
                .ok()
                .and_then(|(_, session)| session.as_ref());
            if let Some(key) = &member_key {
                let m = swarm_member_mut(room, key)?;
                m.status = "waiting".to_string();
                if let Some(cid) = bound_session_id {
                    m.agent_session_id = Some(cid.clone());
                }
            }
            let (message, relays) = match reply {
                Ok((content, _)) => {
                    let mentions = parse_swarm_mentions(&content, &room.members);
                    let relays = if room.relay_enabled && hop < SWARM_MAX_HOP {
                        mentions.clone()
                    } else {
                        Vec::new()
                    };
                    (
                        SwarmMessage {
                            sender_type: sender_type.to_string(),
                            sender_name: sender_name.to_string(),
                            agent_type: msg_agent_type,
                            member_id: msg_member_id,
                            content,
                            mentions,
                            kind: if proactive_ping || hop > 0 {
                                "progress"
                            } else {
                                "message"
                            }
                            .into(),
                            ..SwarmMessage::default()
                        },
                        relays,
                    )
                }
                Err(err) => (
                    SwarmMessage {
                        sender_name: "系统".to_string(),
                        content: format!("{sender_name} 回复失败：{err}"),
                        kind: "error".into(),
                        ..SwarmMessage::default()
                    },
                    Vec::new(),
                ),
            };
            let now = now_ms();
            let (id, _, _) = galaxia::push_room_message(
                room,
                SwarmMessage {
                    id: nexus_id(),
                    refs: vec![trigger_ref],
                    proactive: proactive_ping || hop > 0,
                    timestamp_ms: now,
                    ..message
                },
            );
            room.updated_at_ms = now;
            Ok((!relays.is_empty()).then(|| SwarmRelay {
                trigger_id: id,
                targets: relays,
            }))
        })
        .await?;
        emit_update(&self.app, &state).await;
        Ok(relays)
    }

    fn spawn_responder(
        &self,
        pending: &mut JoinSet<(u8, Result<Option<SwarmRelay>, String>)>,
        target: Option<String>,
        hop: u8,
    ) {
        let chain = self.clone();
        pending.spawn(async move { (hop, chain.respond(target, hop).await) });
    }

    pub(super) async fn run(self, targets: Vec<Option<String>>, first_hop: u8, mut visited: HashSet<String>) {
        let mut pending = JoinSet::new();
        for target in targets {
            if target
                .as_ref()
                .is_none_or(|key| visited.insert(key.to_lowercase()))
            {
                self.spawn_responder(&mut pending, target, first_hop);
            }
        }
        while let Some(result) = pending.join_next().await {
            match result {
                Ok((hop, Ok(Some(relay)))) => {
                    let chain = Self {
                        trigger_id: relay.trigger_id,
                        ..self.clone()
                    };
                    for target in relay.targets {
                        if visited.insert(target.to_lowercase()) {
                            chain.spawn_responder(&mut pending, Some(target), hop + 1);
                        }
                    }
                }
                Ok((_, Ok(None))) => {}
                Ok((_, Err(err))) => eprintln!("保存 Swarm 回复失败: {err}"),
                Err(err) => eprintln!("Swarm 回复任务异常: {err}"),
            }
        }
    }
}

#[tauri::command]
pub async fn swarm_post_message(
    app: AppHandle,
    state: State<'_, AppState>,
    room_id: String,
    content: String,
    live_context: Option<String>,
) -> Result<NexusState, String> {
    let content = content.trim();
    if content.is_empty() {
        return Err("消息不能为空".to_string());
    }
    let gateway = plugins::require_gateway(&state).await;
    let anchor_id = nexus_id();
    let (snapshot, targets) = update_state(&state, |nexus| {
        let room = swarm_room_mut(nexus, &room_id)?;
        galaxia::require_regular(room)?;
        let mentions = parse_swarm_mentions(content, &room.members);
        let targets = if mentions.is_empty() {
            gateway?;
            vec![None]
        } else {
            mentions.iter().cloned().map(Some).collect()
        };
        let now = now_ms();
        galaxia::push_room_message(
            room,
            SwarmMessage {
                id: anchor_id.clone(),
                sender_type: "user".to_string(),
                sender_name: "用户".to_string(),
                content: content.to_string(),
                mentions,
                timestamp_ms: now,
                ..SwarmMessage::default()
            },
        );
        room.updated_at_ms = now;
        Ok(targets)
    })
    .await?;
    emit_update(&app, &state).await;
    let chain = SwarmChain {
        app,
        room_id,
        trigger_id: anchor_id.clone(),
        anchor_id,
        live_context: live_context.unwrap_or_default(),
    };
    tauri::async_runtime::spawn(chain.run(targets, 0, HashSet::new()));
    Ok(snapshot)
}

#[tauri::command]
pub async fn swarm_proactive_ping(
    app: AppHandle,
    state: State<'_, AppState>,
    room_id: String,
    agent_type: String,
    live_context: Option<String>,
) -> Result<NexusState, String> {
    let resolved_key = {
        let nexus = state.nexus_state.read().await;
        let room = nexus
            .swarm_rooms
            .iter()
            .find(|r| r.id == room_id)
            .ok_or_else(|| "找不到 Swarm 群聊".to_string())?;
        swarm_member_ref(room, &agent_type)
            .map(|m| m.effective_id().to_string())
            .ok_or_else(|| format!("Swarm 群聊中找不到成员 {}", agent_type.trim()))?
    };
    let turn = SwarmChain::responder_lock(&room_id, Some(&resolved_key))
        .await
        .try_lock_owned()
        .map_err(|_| "该成员正在回复".to_string())?;
    let anchor_id = nexus_id();
    let (snapshot, key) = update_state(&state, |nexus| {
        let room = swarm_room_mut(nexus, &room_id)?;
        galaxia::require_regular(room)?;
        let member = swarm_member_mut(room, &resolved_key)?;
        member.status = "working".to_string();
        let key = member.effective_id().to_string();
        let content = format!("请 {} 主动发言。", member.display_name);
        let now = now_ms();
        galaxia::push_room_message(
            room,
            SwarmMessage {
                id: anchor_id.clone(),
                sender_name: "系统".to_string(),
                content,
                kind: "progress".into(),
                mentions: vec![key.clone()],
                timestamp_ms: now,
                ..SwarmMessage::default()
            },
        );
        room.updated_at_ms = now;
        Ok(key)
    })
    .await?;
    emit_update(&app, &state).await;
    let chain = SwarmChain {
        app,
        room_id,
        trigger_id: anchor_id.clone(),
        anchor_id,
        live_context: live_context.unwrap_or_default(),
    };
    let claimed = snapshot.clone();
    tauri::async_runtime::spawn(async move {
        let visited = HashSet::from([key.to_lowercase()]);
        let result = chain.reply(&claimed, Some(key), 0, true).await;
        drop(turn);
        match result {
            Ok(Some(relay)) => {
                SwarmChain {
                    trigger_id: relay.trigger_id,
                    ..chain
                }
                .run(relay.targets.into_iter().map(Some).collect(), 1, visited)
                .await
            }
            Ok(None) => {}
            Err(err) => eprintln!("保存 Swarm 主动发言失败: {err}"),
        }
    });
    Ok(snapshot)
}

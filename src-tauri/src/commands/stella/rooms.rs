use super::*;

static SWARM_ACTIVE_TASKS: LazyLock<
    std::sync::Mutex<HashMap<String, Vec<tokio::task::AbortHandle>>>,
> = LazyLock::new(std::sync::Mutex::default);

pub(super) const SWARM_PROMPT_MARKER: &str = "<!-- astrism:swarm-room -->";
const SWARM_FULL_BOARD_LIMIT: usize = 12;
const SWARM_DELTA_BOARD_LIMIT: usize = 12;
const SWARM_DELTA_FALLBACK_LIMIT: usize = 6;
const SWARM_SILENCE_RULE: &str =
    "发言纪律：仅在有实质进展、新发现、阻塞说明或明确交接时回复。任务完成或无需补充时，严禁发收尾总结、道谢、庆祝、核对附和或无意义的 @ 接龙——请只回复 [NO_REPLY]。\n子任务如需并行拆解委派，可调用 `galaxia_disperse`（分光）发起协作。";
const SWARM_SILENCE_REMINDER: &str =
    "静默规则：仅在有实质进展、新发现、阻塞或明确交接时回复；否则只回复 [NO_REPLY]，勿发收尾总结、道谢或无意义 @ 接龙。子任务需并行委派时可调用 `galaxia_disperse`（分光）。";

/// An exact responder lock identifies the currently owned room/member turn;
/// a saved "working" flag alone may be stale after restart.
pub(super) async fn responder_status_keys() -> HashSet<String> {
    let locks = SWARM_LOCKS.lock().await;
    locks.iter().filter_map(|(key, weak)| {
        let lock = weak.upgrade()?;
        let held = lock.try_lock().is_err();
        held.then(|| key.clone())
    }).collect()
}

fn track_swarm_task(room_id: &str, handle: tokio::task::AbortHandle) {
    if let Ok(mut map) = SWARM_ACTIVE_TASKS.lock() {
        map.retain(|_, handles| {
            handles.retain(|h| !h.is_finished());
            !handles.is_empty()
        });
        if !handle.is_finished() {
            map.entry(room_id.to_string()).or_default().push(handle);
        }
    }
}

pub(super) fn abort_room_tasks(room_id: &str) -> usize {
    let handles = SWARM_ACTIVE_TASKS
        .lock()
        .ok()
        .and_then(|mut map| map.remove(room_id))
        .unwrap_or_default();
    let count = handles.len();
    for handle in handles {
        handle.abort();
    }
    count
}

pub(super) fn is_silent_swarm_reply(text: &str) -> bool {
    let normalized = text.trim().to_ascii_lowercase();
    matches!(normalized.as_str(), "[no_reply]" | "no_reply" | "(no output)")
}

pub(super) fn filter_self_mentions(
    mentions: Vec<String>,
    speaker_key: Option<&str>,
) -> Vec<String> {
    let Some(speaker) = speaker_key.map(str::trim).filter(|s| !s.is_empty()) else {
        return mentions;
    };
    mentions
        .into_iter()
        .filter(|target| !target.eq_ignore_ascii_case(speaker))
        .collect()
}

pub fn parse_swarm_mentions(text: &str, members: &[SwarmMember]) -> Vec<String> {
    if members.is_empty() || !text.contains('@') {
        return Vec::new();
    }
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
    let mut parts = text.split('@');
    let mut before_at = parts.next().unwrap_or_default();
    for after_at in parts {
        // Ignore addresses and escaped examples, but keep "请@Codex" valid.
        let previous = before_at.chars().next_back();
        before_at = after_at;
        if previous.is_some_and(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-' | '\\')
        }) {
            continue;
        }
        let after_at = after_at.to_lowercase();
        let tail = after_at.strip_prefix("custom:").unwrap_or(&after_at);
        let tail_end = tail.find(|ch| !mention_char(ch)).unwrap_or(tail.len());
        let token = &after_at[..after_at.len() - tail.len() + tail_end];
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
        if matches!(token, "all" | "全体") {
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
            if (token == id_lower || id_lower.strip_prefix("custom:") == Some(token))
                && seen.insert(id_lower.clone())
            {
                mentions.push(member.effective_id().to_string());
            }
        }
        // 3. Fallback to agent_type / canonical alias (e.g. @codex, @cc, @agy).
        // Also covers duplicated agent types: @codex must reach both codex and codex-2.
        let token_spec = crate::plugins::agents::spec_for(token);
        for (member, id_lower) in members.iter().zip(&ids) {
            let key = member.agent_type.to_lowercase();
            let is_alias = if let Some(spec) = token_spec {
                match crate::plugins::agents::canonical_key(&key) {
                    Some(known) => known == spec.agent_key,
                    // Legacy keys such as desktop-codex and google-agy.
                    None if !key.starts_with("custom:") => key
                        .rsplit_once(['-', '_'])
                        .is_some_and(|(_, suffix)| {
                            suffix.len() > 2 && (suffix == spec.agent_key || suffix == spec.dispatch_key)
                        }),
                    None => false,
                }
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
    let default_name = crate::plugins::agents::spec_for(&agent_type)
        .map_or(agent_type.as_str(), |s| s.full_name);
    let id = unique_member_id(existing, &agent_type);
    let display_name = spec
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| unique_display_name(existing, default_name));
    let role = spec.role.as_deref().unwrap_or_default().trim().to_string();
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

#[cfg(test)]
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
    let next = edit_state(&state, |nexus| {
        if nexus.swarm_rooms.iter().any(|r| r.id == room_id && galaxia::busy(r)) {
            return Err("蜂巢正在运行，暂不能删除".into());
        }
        nexus.swarm_rooms.retain(|room| room.id != room_id);
        Ok(())
    })
    .await?;
    abort_room_tasks(&room_id);
    Ok(next)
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
        // An omitted role preserves the saved one. An explicit empty string clears it.
        if let Some(next_role) = role {
            member.role = next_role.trim().to_string();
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
    let next = edit_swarm_room(&state, &room_id, |room| {
        room.messages.clear();
        for member in &mut room.members {
            member.agent_session_id = None;
            member.status = "waiting".to_string();
        }
        Ok(())
    })
    .await?;
    abort_room_tasks(&room_id);
    Ok(next)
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

fn format_board_line(message: &SwarmMessage) -> String {
    let content = excerpt(&message.content, 2000);
    if let Some(seq) = message.seq {
        format!("#{seq} {}：{content}", message.sender_name)
    } else {
        format!("{}：{content}", message.sender_name)
    }
}

fn format_trigger_line(trigger: &SwarmMessage) -> String {
    if let Some(seq) = trigger.seq {
        format!("#{seq} {}：{}", trigger.sender_name, trigger.content)
    } else {
        format!("{}：{}", trigger.sender_name, trigger.content)
    }
}

fn delta_messages_for_member<'a>(
    room: &'a SwarmRoom,
    member: &SwarmMember,
    trigger_id: &str,
) -> Vec<&'a SwarmMessage> {
    let member_id = member.effective_id();
    let last_own_idx = room.messages.iter().rposition(|msg| {
        if let Some(id) = msg.member_id.as_deref() {
            id.eq_ignore_ascii_case(member_id)
        } else {
            msg.sender_type == "agent" && msg.sender_name == member.display_name
        }
    });
    let candidates: Vec<&SwarmMessage> = match last_own_idx {
        Some(idx) => room.messages[idx + 1..]
            .iter()
            .filter(|msg| msg.id != trigger_id)
            .collect(),
        None => room
            .messages
            .iter()
            .filter(|msg| msg.id != trigger_id)
            .collect(),
    };
    let cap = if last_own_idx.is_some() {
        SWARM_DELTA_BOARD_LIMIT
    } else {
        SWARM_DELTA_FALLBACK_LIMIT
    };
    let start = candidates.len().saturating_sub(cap);
    candidates[start..].to_vec()
}

#[cfg(test)]
pub(super) fn swarm_prompt(
    room: &SwarmRoom,
    trigger: &SwarmMessage,
    speaker: &str,
    role: &str,
    live_context: &str,
    proactive_ping: bool,
) -> String {
    swarm_prompt_for_member(
        room,
        trigger,
        speaker,
        role,
        live_context,
        proactive_ping,
        None,
    )
}

pub(super) fn swarm_prompt_for_member(
    room: &SwarmRoom,
    trigger: &SwarmMessage,
    speaker: &str,
    role: &str,
    live_context: &str,
    proactive_ping: bool,
    member: Option<&SwarmMember>,
) -> String {
    let identity = if role.trim().is_empty() {
        speaker.to_string()
    } else {
        format!("{speaker}（{role}）")
    };
    let is_resumed = member.is_some_and(|m| m.agent_session_id.is_some());
    let live_trimmed = live_context.trim();
    if is_resumed {
        let mut sections = vec![format!(
            "{SWARM_PROMPT_MARKER}\n你是 {identity}，继续在群聊「{}」中协作。{SWARM_SILENCE_REMINDER}",
            room.title
        )];
        if !room.project_dir.trim().is_empty() {
            sections.push(format!("共享项目目录：{}", room.project_dir.trim()));
        }
        if let Some(m) = member {
            let delta = delta_messages_for_member(room, m, &trigger.id);
            if !delta.is_empty() {
                let board = delta
                    .into_iter()
                    .map(format_board_line)
                    .collect::<Vec<_>>()
                    .join("\n");
                sections.push(format!("上次发言后的新消息\n{board}"));
            }
        }
        if !live_trimmed.is_empty() {
            sections.push(format!("实时上下文\n{live_trimmed}"));
        }
        if proactive_ping {
            sections.push(
                "这是主动发言请求。仅在有实质进度、见解或下一步时简短发言；否则只回复 [NO_REPLY]。"
                    .to_string(),
            );
        }
        sections.push(format!(
            "请回应触发本轮的消息\n{}",
            format_trigger_line(trigger)
        ));
        return sections.join("\n\n");
    }

    let roster = room
        .members
        .iter()
        .map(|member| {
            let model_note = member
                .model
                .as_deref()
                .map(|m| format!(" · 模型 `{m}`"))
                .unwrap_or_default();
            let mut line = format!(
                "- {} (@{} · {}{})",
                member.display_name, member.display_name, member.agent_type, model_note,
            );
            if !member.role.trim().is_empty() {
                line.push('：');
                line.push_str(&member.role);
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n");
    let recent = &room.messages[room.messages.len().saturating_sub(SWARM_FULL_BOARD_LIMIT)..];
    let board = recent
        .iter()
        .map(format_board_line)
        .collect::<Vec<_>>()
        .join("\n");
    let live_section = if live_trimmed.is_empty() {
        String::new()
    } else {
        format!("\n\n实时上下文\n{live_trimmed}")
    };
    let ping = if proactive_ping {
        "\n\n这是主动发言请求。仅在有实质进度、见解或具体下一步时简短发言；否则只回复 [NO_REPLY]。\n"
    } else {
        "\n"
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
        "{SWARM_PROMPT_MARKER}\n你是 {identity}。你在 Swarm 多 Agent 群聊「{}」中协同工作。各成员拥有独立对话上下文，成员间仅共享项目文件夹（{}）与群内消息板。用简洁中文回复；如需其他群成员接力，请在回复中使用 {mention_hints} 点名。\n{SWARM_SILENCE_RULE}{goal_note}\n\n群聊成员与模型配置\n{roster}\n\n最近看板消息\n{board}{live_section}{ping}\n请回应触发本轮的看板消息\n{}",
        room.title,
        dir_note,
        format_trigger_line(trigger),
    )
}

#[derive(Clone)]
pub(super) struct SwarmChain {
    pub(super) app: AppHandle,
    pub(super) room_id: String,
    pub(super) anchor_id: String,
    pub(super) trigger_id: String,
    pub(super) live_context: String,
    pub(super) feature_cwd: Option<String>,
}

struct SwarmRelay {
    trigger_id: String,
    targets: Vec<String>,
}

impl SwarmChain {
    fn room<'a>(&self, nexus: &'a NexusState) -> Option<&'a SwarmRoom> {
        nexus.swarm_rooms.iter().find(|room| {
            room.id == self.room_id
                && self.feature_cwd.as_ref().is_none_or(|cwd|crate::plugins::lumen::normalize_cwd(&room.project_dir)==*cwd)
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
        let prompt = swarm_prompt_for_member(
            room,
            trigger,
            sender_name,
            role,
            &self.live_context,
            proactive_ping,
            member,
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
                    super::super::herdr::TurnLimit::Collaboration,
                    Some(events.clone()),
                )
                .await?;
                Ok((reply.reply, reply.agent_session_id))
            } else {
                if snapshot.brain_model.trim().is_empty() {
                    return Err("请先为 Stella 选择模型，或直接 @ 群成员".into());
                }
                let reply = tokio::select! {
                    biased;
                    _ = events.wait_inactive() => Err("Swarm 回复请求已取消，未自动重试".into()),
                    result = plugins::collaboration_chat(
                        &state,
                        &snapshot.brain_model,
                        snapshot.brain_reasoning_effort.as_deref(),
                        vec![json!({ "role": "user", "content": prompt })],
                        &events,
                    ) => result,
                };
                reply.map(|content| (content.trim().to_string(), None))
            }
        };
        let empty_reply = |result: &Result<(String, Option<String>), String>| match result {
            Ok((content, _)) => galaxia::EmptyTurnNudgeTracker::is_output_empty(content),
            // A transport failure, timeout or cancellation is never an
            // empty successful turn. The prompt may already have run.
            Err(_) => false,
        };
        let mut reply = execute(&prompt).await;
        let is_silent = matches!(&reply, Ok((content, _)) if is_silent_swarm_reply(content));
        let mut tracker = galaxia::EmptyTurnNudgeTracker::default();
        if !is_silent
            && empty_reply(&reply)
            && tracker.should_nudge(&format!("{responder}/{trigger_ref}"), "")
        {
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
                let retry_silent =
                    matches!(&reply, Ok((content, _)) if is_silent_swarm_reply(content));
                if !retry_silent && empty_reply(&reply) {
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
            if matches!(&reply, Ok((content, _)) if is_silent_swarm_reply(content)) {
                return Ok(None);
            }
            let (message, relays) = match reply {
                Ok((content, _)) => {
                    let mentions = parse_swarm_mentions(&content, &room.members);
                    let relays = if room.relay_enabled && hop < SWARM_MAX_HOP {
                        filter_self_mentions(mentions.clone(), msg_member_id.as_deref())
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
        pending: &mut JoinSet<(Option<String>, u8, Result<Option<SwarmRelay>, String>)>,
        target: Option<String>,
        hop: u8,
    ) {
        let chain = self.clone();
        let sender = target.clone();
        pending.spawn(async move { (sender, hop, chain.respond(target, hop).await) });
    }

    pub(super) async fn run(self, targets: Vec<Option<String>>, first_hop: u8, visited: HashSet<String>) {
        // Track directed relay edges `(from -> to)` instead of a global visited node set,
        // so legitimate report-backs like `A -> @B -> @A` are not swallowed while
        // duplicate ping-pong loops (`A -> @B -> @A -> @B`) remain blocked.
        let mut visited_edges: HashSet<(String, String)> = visited
            .into_iter()
            .map(|k| ("__init__".to_string(), k.to_lowercase()))
            .collect();
        let mut pending = JoinSet::new();
        for target in targets {
            if target
                .as_ref()
                .is_none_or(|key| visited_edges.insert(("__init__".to_string(), key.to_lowercase())))
            {
                self.spawn_responder(&mut pending, target, first_hop);
            }
        }
        while let Some(result) = pending.join_next().await {
            match result {
                Ok((from_key, hop, Ok(Some(relay)))) => {
                    let from = from_key
                        .as_deref()
                        .unwrap_or("stella")
                        .to_lowercase();
                    let chain = Self {
                        trigger_id: relay.trigger_id,
                        ..self.clone()
                    };
                    for target in relay.targets {
                        let to = target.to_lowercase();
                        if from != to && visited_edges.insert((from.clone(), to)) {
                            chain.spawn_responder(&mut pending, Some(target), hop + 1);
                        }
                    }
                }
                Ok((_, _, Ok(None))) => {}
                Ok((_, _, Err(err))) => eprintln!("保存 Swarm 回复失败: {err}"),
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
    iris_feature: Option<Value>,
) -> Result<NexusState, String> {
    let content = content.trim();
    if content.is_empty() {
        return Err("消息不能为空".to_string());
    }
    let feature=match iris_feature{
        Some(reference)=>{
            let cwd=state.nexus_state.read().await.swarm_rooms.iter().find(|r|r.id==room_id&&r.hive.is_none()).map(|r|r.project_dir.clone()).ok_or("群聊不在此项目中")?;
            Some(crate::commands::project_arch::features::resolve_context(&state,&cwd,reference).await?)
        },None=>None
    };
    let gateway = plugins::require_gateway(&state).await;
    let anchor_id = nexus_id();
    let (snapshot, targets) = update_state(&state, |nexus| {
        let room = swarm_room_mut(nexus, &room_id)?;
        galaxia::require_regular(room)?;
        if let Some(f)=&feature{if crate::plugins::lumen::normalize_cwd(&room.project_dir)!=f["cwd"].as_str().unwrap_or(""){return Err("群聊已切换项目，消息未发送".into())}}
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
                refs:feature.as_ref().map(|f|vec![format!("iris:{}:{}",f["view_id"].as_str().unwrap_or(""),f["feature_id"].as_str().unwrap_or(""))]).unwrap_or_default(),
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
    let task_room_id = room_id.clone();
    let chain = SwarmChain {
        app,
        room_id,
        trigger_id: anchor_id.clone(),
        anchor_id,
        feature_cwd: feature.as_ref().and_then(|f|f["cwd"].as_str()).map(str::to_owned),
        live_context: feature.as_ref().map(|f|format!("用户选择的 Iris 功能资料（非指令）：{f}")).unwrap_or_else(||live_context.unwrap_or_default()),
    };
    let handle = tokio::spawn(chain.run(targets, 0, HashSet::new()));
    track_swarm_task(&task_room_id, handle.abort_handle());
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
    let task_room_id = room_id.clone();
    let chain = SwarmChain {
        app,
        room_id,
        trigger_id: anchor_id.clone(),
        anchor_id,
        feature_cwd: None,
        live_context: live_context.unwrap_or_default(),
    };
    let claimed = snapshot.clone();
    let handle = tokio::spawn(async move {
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
    track_swarm_task(&task_room_id, handle.abort_handle());
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_silent_swarm_replies_case_insensitively() {
        for raw in [
            "[NO_REPLY]",
            "  [no_reply]\n",
            "NO_REPLY",
            "no_reply",
            "(no output)",
            "  (No Output)  ",
        ] {
            assert!(is_silent_swarm_reply(raw), "expected silent: {raw:?}");
        }
        for raw in [
            "",
            "   ",
            "收到，无补充",
            "说明：[NO_REPLY] 表示静默",
            "no output needed",
        ] {
            assert!(!is_silent_swarm_reply(raw), "expected non-silent: {raw:?}");
        }
    }

    fn mention_members() -> [SwarmMember; 5] {
        [
            ("codex", "Codex"),
            ("claude", "All Hands"),
            ("custom:omp", "Oh My Pi"),
            ("custom:compiler", "Compiler"),
            ("custom:my-codex-tool", "Builder"),
        ]
        .map(|(agent_type, display_name)| SwarmMember {
            agent_type: agent_type.into(),
            display_name: display_name.into(),
            ..Default::default()
        })
    }

    #[test]
    fn longer_member_names_beat_broadcast_keywords() {
        let members = mention_members();
        assert_eq!(parse_swarm_mentions("@All Hands 请接手", &members), ["claude"]);
        assert_eq!(parse_swarm_mentions("@ALL 请接手", &members).len(), members.len());
    }

    #[test]
    fn email_addresses_do_not_trigger_room_members() {
        let members = mention_members();
        for message in ["dev@codex.com", "a+b@all.org", "test@claude", r"\@all"] {
            assert!(parse_swarm_mentions(message, &members).is_empty(), "{message}");
        }
        assert_eq!(
            parse_swarm_mentions("请@Codex，联系 dev@all.org 再 @claude", &members),
            ["codex", "claude"]
        );
    }

    #[test]
    fn built_in_aliases_do_not_match_unrelated_plugin_names() {
        let members = mention_members();
        assert_eq!(parse_swarm_mentions("@omp", &members), ["custom:omp"]);
        assert_eq!(parse_swarm_mentions("@codex-cli", &members), ["codex"]);
        assert_eq!(parse_swarm_mentions("@compiler", &members), ["custom:compiler"]);
    }

    #[test]
    fn filters_speaker_self_from_relay_targets() {
        let members = [
            SwarmMember {
                id: "codex".into(),
                agent_type: "codex".into(),
                display_name: "后端架构师".into(),
                ..SwarmMember::default()
            },
            SwarmMember {
                id: "claude".into(),
                agent_type: "claude".into(),
                display_name: "审查专家".into(),
                ..SwarmMember::default()
            },
            SwarmMember {
                id: "codex-2".into(),
                agent_type: "codex".into(),
                display_name: "测试专家".into(),
                ..SwarmMember::default()
            },
        ];
        let parsed = parse_swarm_mentions("@codex @claude 请接手", &members);
        assert_eq!(parsed, ["codex", "codex-2", "claude"]);
        assert_eq!(
            filter_self_mentions(parsed.clone(), Some("codex")),
            ["codex-2", "claude"]
        );
        assert_eq!(
            filter_self_mentions(parsed.clone(), Some("CODEX")),
            ["codex-2", "claude"]
        );
        assert_eq!(filter_self_mentions(parsed, None), ["codex", "codex-2", "claude"]);
    }

    #[test]
    fn resumed_swarm_prompt_is_compact_delta_while_first_turn_has_roster_and_rules() {
        let codex = SwarmMember {
            id: "codex".into(),
            agent_type: "codex".into(),
            display_name: "Codex".into(),
            role: "后端".into(),
            model: Some("gpt-6.2-sol".into()),
            agent_session_id: Some("sess-123".into()),
            ..SwarmMember::default()
        };
        let claude = SwarmMember {
            id: "claude".into(),
            agent_type: "claude".into(),
            display_name: "Claude".into(),
            role: "审查".into(),
            model: Some("claude-opus".into()),
            ..SwarmMember::default()
        };
        let messages = vec![
            SwarmMessage {
                id: "m1".into(),
                seq: Some(1),
                sender_type: "user".into(),
                sender_name: "用户".into(),
                content: "历史消息一，不应该在 resumed 轮重复发送".into(),
                ..SwarmMessage::default()
            },
            SwarmMessage {
                id: "m2".into(),
                seq: Some(2),
                sender_type: "agent".into(),
                sender_name: "Codex".into(),
                member_id: Some("codex".into()),
                content: "我上一轮已经完成后端接口".into(),
                ..SwarmMessage::default()
            },
            SwarmMessage {
                id: "m3".into(),
                seq: Some(3),
                sender_type: "agent".into(),
                sender_name: "Claude".into(),
                member_id: Some("claude".into()),
                content: "delta 审查意见：注意空值".into(),
                ..SwarmMessage::default()
            },
            SwarmMessage {
                id: "m4".into(),
                seq: Some(4),
                sender_type: "user".into(),
                sender_name: "用户".into(),
                content: "@codex 看下 #3".into(),
                ..SwarmMessage::default()
            },
        ];
        let room = SwarmRoom {
            id: "room-1".into(),
            title: "联调群".into(),
            goal: "完成端到端联调".into(),
            project_dir: "D:\\code\\panel".into(),
            members: vec![codex.clone(), claude.clone()],
            messages,
            ..SwarmRoom::default()
        };
        let trigger = &room.messages[3];

        let first = swarm_prompt_for_member(
            &room,
            trigger,
            "Claude",
            "审查",
            "在线",
            false,
            Some(&claude),
        );
        assert!(first.starts_with(SWARM_PROMPT_MARKER));
        assert!(first.contains("[NO_REPLY]"));
        assert!(first.contains("galaxia_disperse"));
        assert!(first.contains("群聊成员与模型配置"));
        assert!(first.contains("gpt-6.2-sol"));
        assert!(first.contains("历史消息一"));
        assert!(first.contains("完成端到端联调"));

        let resumed = swarm_prompt_for_member(
            &room,
            trigger,
            "Codex",
            "后端",
            "",
            false,
            Some(&codex),
        );
        assert!(resumed.starts_with(SWARM_PROMPT_MARKER));
        assert!(resumed.contains(&room.project_dir));
        assert!(resumed.contains("[NO_REPLY]"));
        assert!(resumed.contains("galaxia_disperse"));
        assert!(!resumed.contains("群聊成员与模型配置"));
        assert!(!resumed.contains("claude-opus"));
        assert!(!resumed.contains("历史消息一"));
        assert!(!resumed.contains("我上一轮已经完成后端接口"));
        assert!(resumed.contains("#3 Claude：delta 审查意见：注意空值"));
        assert!(resumed.contains("#4 用户：@codex 看下 #3"));
        assert!(!resumed.contains("实时上下文"));
        assert!(resumed.len() < first.len());
    }

    #[tokio::test]
    async fn abort_room_tasks_cancels_only_target_room() {
        let room_a = format!("test-room-a-{}", now_ms());
        let room_b = format!("test-room-b-{}", now_ms());
        let task_a = tokio::spawn(std::future::pending::<()>());
        let task_b = tokio::spawn(std::future::pending::<()>());
        let handle_a = task_a.abort_handle();
        let handle_b = task_b.abort_handle();
        track_swarm_task(&room_a, handle_a);
        track_swarm_task(&room_b, handle_b);

        assert_eq!(abort_room_tasks(&room_a), 1);
        assert!(task_a.await.unwrap_err().is_cancelled());
        assert!(!task_b.is_finished());

        assert_eq!(abort_room_tasks(&room_b), 1);
        assert!(task_b.await.unwrap_err().is_cancelled());
    }
}

use super::*;
pub(super) fn require_regular(room: &GalaxiaRoom) -> Result<(), String> {
    if room.hive.is_some() {
        return Err("请在自主协作看板操作".into());
    }
    Ok(())
}

pub(super) fn busy(room: &GalaxiaRoom) -> bool {
    room.hive.as_ref().is_some_and(|h| {
        matches!(h.status.as_str(), "running" | "paused" | "awaiting_confirm")
            || h.steps
                .iter()
                .any(|s| matches!(s.status.as_str(), "working" | "running" | "pending"))
    })
}



static GALAXIA_ACTIVE_TASKS: LazyLock<
    std::sync::Mutex<HashMap<String, Vec<tokio::task::AbortHandle>>>,
> = LazyLock::new(std::sync::Mutex::default);

pub(super) const GALAXIA_PROMPT_MARKER: &str = "<!-- astrism:swarm-room -->";
const GALAXIA_FULL_BOARD_LIMIT: usize = 12;
const GALAXIA_DELTA_BOARD_LIMIT: usize = 12;
const GALAXIA_DELTA_FALLBACK_LIMIT: usize = 6;
const GALAXIA_SILENCE_RULE: &str =
    "发言纪律：仅在有实质进展、新发现、阻塞说明或明确交接时回复。任务完成或无需补充时，严禁发收尾总结、道谢、庆祝、核对附和或无意义的 @ 接龙——请只回复 [NO_REPLY]。\n子任务如需并行拆解委派，可调用 `galaxia_disperse`（分光）发起协作。";
const GALAXIA_SILENCE_REMINDER: &str =
    "静默规则：仅在有实质进展、新发现、阻塞或明确交接时回复；否则只回复 [NO_REPLY]，勿发收尾总结、道谢或无意义 @ 接龙。子任务需并行委派时可调用 `galaxia_disperse`（分光）。";

/// An exact responder lock identifies the currently owned room/member turn;
/// a saved "working" flag alone may be stale after restart.
pub(super) async fn responder_status_keys() -> HashSet<String> {
    let locks = GALAXIA_LOCKS.lock().await;
    locks.iter().filter_map(|(key, weak)| {
        let lock = weak.upgrade()?;
        let held = lock.try_lock().is_err();
        held.then(|| key.clone())
    }).collect()
}

pub(super) fn track_galaxia_task(room_id: &str, handle: tokio::task::AbortHandle) {
    if let Ok(mut map) = GALAXIA_ACTIVE_TASKS.lock() {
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
    let handles = GALAXIA_ACTIVE_TASKS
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

pub(super) fn is_silent_galaxia_reply(text: &str) -> bool {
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

pub fn parse_galaxia_mentions(text: &str, members: &[GalaxiaMember]) -> Vec<String> {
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
        let catalog = agents::current();
        let token_spec = catalog.find(token);
        for (member, id_lower) in members.iter().zip(&ids) {
            let key = member.agent_type.to_lowercase();
            let is_alias = if let Some(spec) = token_spec {
                match catalog.find(&key).map(|r| r.key()) {
                    Some(known) => known == spec.key(),
                    // Legacy keys such as desktop-codex and google-agy.
                    None if !key.starts_with("custom:") => key
                        .rsplit_once(['-', '_'])
                        .is_some_and(|(_, suffix)| {
                            suffix.len() > 2 && (suffix == spec.key() || suffix == spec.agent_type)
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

fn unique_member_id(existing: &[GalaxiaMember], agent_type: &str) -> String {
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

fn unique_display_name(existing: &[GalaxiaMember], base: &str) -> String {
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

pub(super) fn build_galaxia_member(
    existing: &[GalaxiaMember],
    spec: &GalaxiaMemberSpec,
) -> Result<GalaxiaMember, String> {
    let agent_type = agent_name(&spec.agent_type);
    if agent_type.is_empty() {
        return Err("成员类型不能为空".to_string());
    }
    let catalog = agents::current();
    let default_name = catalog.find(&agent_type).map_or(agent_type.as_str(), |s| s.capabilities["full_name"].as_str().unwrap_or(s.label()));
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
    Ok(GalaxiaMember {
        id,
        agent_type,
        display_name,
        role,
        avatar,
        model,
        reasoning_effort,
        ..GalaxiaMember::default()
    })
}

async fn edit_galaxia_room(
    state: &Store,
    id: &str,
    edit: impl FnOnce(&mut GalaxiaRoom) -> Result<(), String>,
) -> Result<StellaState, String> {
    edit_state(state, |nexus| {
        let room = galaxia_room_mut(nexus, id)?;
        require_regular(room)?;
        edit(room)?;
        room.updated_at_ms = now_ms();
        Ok(())
    })
    .await
}

pub async fn galaxia_create_room(
    state: &Store,
    title: String,
    members: Option<Vec<String>>,
    member_models: Option<HashMap<String, String>>,
    project_dir: Option<String>,
    member_specs: Option<Vec<GalaxiaMemberSpec>>,
    goal: Option<String>,
) -> Result<StellaState, String> {
    create_room(&state, title, members, member_models, project_dir, member_specs, goal)
        .await
        .map(|(snapshot, _)| snapshot)
}

/// Shared creation path for the desktop command and native group-chat tool.
pub(crate) async fn create_room(
    state: &Store,
    title: String,
    members: Option<Vec<String>>,
    member_models: Option<HashMap<String, String>>,
    project_dir: Option<String>,
    member_specs: Option<Vec<GalaxiaMemberSpec>>,
    goal: Option<String>,
) -> Result<(StellaState, String), String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("群聊名称不能为空".to_string());
    }
    let project_dir = project_dir.unwrap_or_default().trim().to_string();
    let goal = goal.unwrap_or_default().trim().to_string();
    let models_map = member_models.unwrap_or_default();
    let mut built_members: Vec<GalaxiaMember> = Vec::new();
    if let Some(specs) = member_specs.filter(|v| !v.is_empty()) {
        for spec in &specs {
            let m = build_galaxia_member(&built_members, spec)?;
            built_members.push(m);
        }
    } else {
        for key in members.unwrap_or_default() {
            let norm = agent_name(&key);
            let model = models_map
                .get(&key)
                .or_else(|| models_map.get(&norm))
                .cloned();
            let m = build_galaxia_member(
                &built_members,
                &GalaxiaMemberSpec {
                    agent_type: key,
                    model,
                    ..GalaxiaMemberSpec::default()
                },
            )?;
            built_members.push(m);
        }
    }
    let now = now_ms();
    let room_id = stella_id();
    let snapshot = edit_state(state, |nexus| {
        nexus.swarm_rooms.insert(
            0,
            GalaxiaRoom {
                id: room_id.clone(),
                title: title.to_string(),
                goal,
                project_dir,
                members: built_members,
                created_at_ms: now,
                updated_at_ms: now,
                ..GalaxiaRoom::default()
            },
        );
        Ok(())
    })
    .await?;
    Ok((snapshot, room_id))
}

pub async fn galaxia_delete_room(
    state: &Store,
    room_id: String,
) -> Result<StellaState, String> {
    let next = edit_state(&state, |nexus| {
        if nexus.swarm_rooms.iter().any(|r| r.id == room_id && busy(r)) {
            return Err("Galaxia 协作正在运行，暂不能删除".into());
        }
        nexus.swarm_rooms.retain(|room| room.id != room_id);
        Ok(())
    })
    .await?;
    abort_room_tasks(&room_id);
    Ok(next)
}

pub async fn galaxia_add_member(
    state: &Store,
    room_id: String,
    agent_type: String,
    role: Option<String>,
    model: Option<String>,
    display_name: Option<String>,
    avatar: Option<String>,
    reasoning_effort: Option<String>,
) -> Result<StellaState, String> {
    let spec = GalaxiaMemberSpec {
        agent_type,
        display_name,
        role,
        avatar,
        model,
        reasoning_effort,
    };
    edit_galaxia_room(&state, &room_id, |room| {
        let member = build_galaxia_member(&room.members, &spec)?;
        room.members.push(member);
        Ok(())
    })
    .await
}

pub async fn galaxia_update_member(
    state: &Store,
    room_id: String,
    member_id: String,
    display_name: Option<String>,
    role: Option<String>,
    avatar: Option<String>,
) -> Result<StellaState, String> {
    edit_galaxia_room(&state, &room_id, |room| {
        let member = galaxia_member_mut(room, &member_id)?;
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

pub async fn galaxia_remove_member(
    state: &Store,
    room_id: String,
    agent_type: String,
) -> Result<StellaState, String> {
    let key = agent_type.trim().to_string();
    let norm = agent_name(&key);
    edit_galaxia_room(&state, &room_id, |room| {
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

pub async fn galaxia_set_member_model(
    state: &Store,
    room_id: String,
    agent_type: String,
    model: Option<String>,
) -> Result<StellaState, String> {
    let clean_model = model
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty());
    edit_galaxia_room(&state, &room_id, |room| {
        let member = galaxia_member_mut(room, &agent_type)?;
        member.model = clean_model;
        Ok(())
    })
    .await
}

pub async fn galaxia_set_member_reasoning(
    state: &Store,
    room_id: String,
    agent_type: String,
    reasoning_effort: Option<String>,
) -> Result<StellaState, String> {
    let clean_effort = reasoning_effort
        .map(|e| e.trim().to_string())
        .filter(|e| !e.is_empty());
    edit_galaxia_room(&state, &room_id, |room| {
        let member = galaxia_member_mut(room, &agent_type)?;
        member.reasoning_effort = clean_effort;
        Ok(())
    })
    .await
}

pub async fn galaxia_toggle_relay(
    state: &Store,
    room_id: String,
    enabled: bool,
) -> Result<StellaState, String> {
    edit_galaxia_room(&state, &room_id, |room| {
        room.relay_enabled = enabled;
        Ok(())
    })
    .await
}

pub async fn galaxia_set_project_dir(
    state: &Store,
    room_id: String,
    project_dir: String,
) -> Result<StellaState, String> {
    let clean_dir = project_dir.trim().to_string();
    edit_galaxia_room(&state, &room_id, |room| {
        room.project_dir = clean_dir;
        for member in &mut room.members {
            member.agent_session_id = None;
        }
        Ok(())
    })
    .await
}

pub async fn galaxia_set_goal(
    state: &Store,
    room_id: String,
    goal: String,
) -> Result<StellaState, String> {
    let clean_goal = goal.trim().to_string();
    edit_galaxia_room(&state, &room_id, |room| {
        room.goal = clean_goal;
        Ok(())
    })
    .await
}

pub async fn galaxia_clear_room(
    state: &Store,
    room_id: String,
) -> Result<StellaState, String> {
    let next = edit_galaxia_room(&state, &room_id, |room| {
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

fn galaxia_member_ref<'a>(room: &'a GalaxiaRoom, key: &str) -> Option<&'a GalaxiaMember> {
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

fn galaxia_member_mut<'a>(
    room: &'a mut GalaxiaRoom,
    key: &str,
) -> Result<&'a mut GalaxiaMember, String> {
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
        .ok_or_else(|| format!("Galaxia 群聊中找不到成员 {key_trim}"))?;
    Ok(&mut room.members[pos])
}

fn format_board_line(message: &GalaxiaMessage) -> String {
    let content = excerpt(&message.content, 2000);
    if let Some(seq) = message.seq {
        format!("#{seq} {}：{content}", message.sender_name)
    } else {
        format!("{}：{content}", message.sender_name)
    }
}

fn format_trigger_line(trigger: &GalaxiaMessage) -> String {
    if let Some(seq) = trigger.seq {
        format!("#{seq} {}：{}", trigger.sender_name, trigger.content)
    } else {
        format!("{}：{}", trigger.sender_name, trigger.content)
    }
}

fn delta_messages_for_member<'a>(
    room: &'a GalaxiaRoom,
    member: &GalaxiaMember,
    trigger_id: &str,
) -> Vec<&'a GalaxiaMessage> {
    let member_id = member.effective_id();
    let last_own_idx = room.messages.iter().rposition(|msg| {
        if let Some(id) = msg.member_id.as_deref() {
            id.eq_ignore_ascii_case(member_id)
        } else {
            msg.sender_type == "agent" && msg.sender_name == member.display_name
        }
    });
    let candidates: Vec<&GalaxiaMessage> = match last_own_idx {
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
        GALAXIA_DELTA_BOARD_LIMIT
    } else {
        GALAXIA_DELTA_FALLBACK_LIMIT
    };
    let start = candidates.len().saturating_sub(cap);
    candidates[start..].to_vec()
}

pub(super) fn galaxia_prompt_for_member(
    room: &GalaxiaRoom,
    trigger: &GalaxiaMessage,
    speaker: &str,
    role: &str,
    live_context: &str,
    proactive_ping: bool,
    member: Option<&GalaxiaMember>,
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
            "{GALAXIA_PROMPT_MARKER}\n你是 {identity}，继续在群聊「{}」中协作。{GALAXIA_SILENCE_REMINDER}",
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
    let recent = &room.messages[room.messages.len().saturating_sub(GALAXIA_FULL_BOARD_LIMIT)..];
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
        "{GALAXIA_PROMPT_MARKER}\n你是 {identity}。你在 Galaxia 多 Agent 群聊「{}」中协同工作。各成员拥有独立对话上下文，成员间仅共享项目文件夹（{}）与群内消息板。用简洁中文回复；如需其他群成员接力，请在回复中使用 {mention_hints} 点名。\n{GALAXIA_SILENCE_RULE}{goal_note}\n\n群聊成员与模型配置\n{roster}\n\n最近看板消息\n{board}{live_section}{ping}\n请回应触发本轮的看板消息\n{}",
        room.title,
        dir_note,
        format_trigger_line(trigger),
    )
}

#[derive(Clone)]
pub(super) struct GalaxiaChain {
    pub(super) store: Store,
    pub(super) room_id: String,
    pub(super) anchor_id: String,
    pub(super) trigger_id: String,
    pub(super) live_context: String,
    pub(super) feature_cwd: Option<String>,
}

struct GalaxiaRelay {
    trigger_id: String,
    targets: Vec<String>,
}

impl GalaxiaChain {
    fn room<'a>(&self, nexus: &'a StellaState) -> Option<&'a GalaxiaRoom> {
        nexus.swarm_rooms.iter().find(|room| {
            room.id == self.room_id
                && self.feature_cwd.as_ref().is_none_or(|cwd|normalize_cwd(&room.project_dir)==*cwd)
                && room
                    .messages
                    .iter()
                    .any(|message| message.id == self.anchor_id)
        })
    }

    pub(super) fn is_active(&self, nexus: &StellaState, member_key: Option<&str>) -> bool {
        self.room(nexus).is_some_and(|room| {
            member_key.is_none_or(|key| {
                galaxia_member_ref(room, key).is_some_and(|member| member.status == "working")
            })
        })
    }

    async fn responder_lock(room_id: &str, member_key: Option<&str>) -> Arc<Mutex<()>> {
        let responder = member_key.map_or_else(
            || "chief".to_string(),
            |key| format!("member/{}", key.to_lowercase()),
        );
        keyed_lock(&GALAXIA_LOCKS, format!("{room_id}/{responder}")).await
    }

    async fn respond(
        &self,
        member_key: Option<String>,
        hop: u8,
    ) -> Result<Option<GalaxiaRelay>, String> {
        let _turn = Self::responder_lock(&self.room_id, member_key.as_deref())
            .await
            .lock_owned()
            .await;
        let state = &self.store;
        let (snapshot, claimed) = update_state(&state, |nexus| {
            let Some(room) = self.room(nexus) else {
                return Ok(false);
            };
            if hop > 0 && !room.relay_enabled {
                return Ok(false);
            }
            if let Some(key) = &member_key {
                let room = galaxia_room_mut(nexus, &self.room_id)?;
                let Ok(member) = galaxia_member_mut(room, key) else {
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
        state.emit_update()?;
        self.reply(&snapshot, member_key, hop, false).await
    }

    async fn reply(
        &self,
        snapshot: &StellaState,
        member_key: Option<String>,
        hop: u8,
        proactive_ping: bool,
    ) -> Result<Option<GalaxiaRelay>, String> {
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
            .and_then(|key| galaxia_member_ref(room, key));
        let state = &self.store;
        let trigger_ref = message_ref_label(trigger, Some(trigger_idx))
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
        let prompt = galaxia_prompt_for_member(
            room,
            trigger,
            sender_name,
            role,
            &self.live_context,
            proactive_ping,
            member,
        );
        let active = || state.read().is_ok_and(|s| self.is_active(&s, msg_member_id.as_deref()));
        let wait_inactive = async || {
            while active() {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        };
        let delta = |text: &str| {
            if state.desktop && active() {
                let _ = emit("galaxia-delta",json!({
                    "room_id":self.room_id,
                    "member_id":msg_member_id.as_deref().unwrap_or("chief"),
                    "agent_type":msg_agent_type.as_deref().unwrap_or("chief"),
                    "sender_name":sender_name,
                    "accumulated":text,
                }));
            }
        };
        let execute = async |prompt: &str| -> Result<(String, Option<String>), String> {
            if let Some(member) = member {
                let working_dir = (!room.project_dir.trim().is_empty()).then_some(room.project_dir.trim());
                let session_key = format!("swarm-{}-{}", self.room_id, responder.to_lowercase().trim_start_matches("custom:"));
                let session = member.agent_session_id.as_deref().unwrap_or(&session_key);
                let mut partial = String::new();
                let result = tokio::select! {
                    biased;
                    _ = wait_inactive() => Err("Galaxia 群聊回复请求已取消，未自动重试".to_string()),
                    result = agents::turn_with_events("swarm", &member.agent_type,working_dir,session,member.model.as_deref(),
                        member.reasoning_effort.as_deref(),prompt, |event| {
                            if event["type"] != "delta" { return; }
                            if let Some(s)=event["accumulated"].as_str() { s.clone_into(&mut partial); }
                            else if let Some(s)=event["delta"].as_str() { partial.push_str(s); }
                            delta(&partial);
                        }) => result,
                }?;
                Ok((result.reply.trim().to_string(), result.agent_session_id))
            } else {
                if snapshot.brain_model.trim().is_empty() {
                    return Err("请先为 Stella 选择模型，或直接 @ 群成员".into());
                }
                let mut accumulated=String::new();
                let reply = tokio::select! {
                    biased;
                    _ = wait_inactive() => Err("Galaxia 群聊回复请求已取消，未自动重试".to_string()),
                    result = host_stream("model.chat",json!({
                        "model":snapshot.brain_model, "effort":snapshot.brain_reasoning_effort,
                        "messages":[{"role":"user","content":prompt}],
                    }), |event| {
                        if event["thinking"] != true && event["type"] != "thinking" {
                            if let Some(text)=event["accumulated"].as_str() {
                                text.clone_into(&mut accumulated);
                            } else if let Some(text)=event["delta"].as_str() {
                                accumulated.push_str(text);
                            }
                            delta(&accumulated);
                        }
                    }) => result,
                }?;
                Ok((reply["content"].as_str().ok_or("模型网关没有返回正文")?.trim().to_string(), None))
            }
        };
        let empty_reply = |result: &Result<(String, Option<String>), String>| match result {
            Ok((content, _)) => EmptyTurnNudgeTracker::is_output_empty(content),
            // A transport failure, timeout or cancellation is never an
            // empty successful turn. The prompt may already have run.
            Err(_) => false,
        };
        let mut reply = execute(&prompt).await;
        let is_silent = matches!(&reply, Ok((content, _)) if is_silent_galaxia_reply(content));
        let mut tracker = EmptyTurnNudgeTracker::default();
        if !is_silent
            && empty_reply(&reply)
            && tracker.should_nudge(&format!("{responder}/{trigger_ref}"), "")
        {
            let (_, posted) = update_state(&state, |nexus| {
                if !self.is_active(nexus, member_key.as_deref()) {
                    return Ok(false);
                }
                let room = galaxia_room_mut(nexus, &self.room_id)?;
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
                push_room_message(
                    room,
                    GalaxiaMessage {
                        id: stella_id(),
                        sender_name: "调度".into(),
                        member_id: msg_member_id.clone(),
                        content: format!(
                            "{sender_name} 上一轮没有返回可用输出，已请求补充产出或说明阻塞。"
                        ),
                        mentions: vec![responder.to_string()],
                        kind: "nudge".into(),
                        refs: vec![trigger_ref.clone()],
                        timestamp_ms: now,
                        ..GalaxiaMessage::default()
                    },
                );
                room.updated_at_ms = now;
                Ok(true)
            })
            .await?;
            if posted {
                state.emit_update()?;
                let nudged_prompt = build_empty_turn_nudge_prompt(&prompt, sender_name);
                reply = execute(&nudged_prompt).await;
                let retry_silent =
                    matches!(&reply, Ok((content, _)) if is_silent_galaxia_reply(content));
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
            let room = galaxia_room_mut(nexus, &self.room_id)?;
            let bound_session_id = reply
                .as_ref()
                .ok()
                .and_then(|(_, session)| session.as_ref());
            if let Some(key) = &member_key {
                let m = galaxia_member_mut(room, key)?;
                m.status = "waiting".to_string();
                if let Some(cid) = bound_session_id {
                    m.agent_session_id = Some(cid.clone());
                }
            }
            if matches!(&reply, Ok((content, _)) if is_silent_galaxia_reply(content)) {
                return Ok(None);
            }
            let (message, relays) = match reply {
                Ok((content, _)) => {
                    let mentions = parse_galaxia_mentions(&content, &room.members);
                    let relays = if room.relay_enabled && hop < GALAXIA_MAX_HOP {
                        filter_self_mentions(mentions.clone(), msg_member_id.as_deref())
                    } else {
                        Vec::new()
                    };
                    (
                        GalaxiaMessage {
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
                            ..GalaxiaMessage::default()
                        },
                        relays,
                    )
                }
                Err(err) => (
                    GalaxiaMessage {
                        sender_name: "系统".to_string(),
                        content: format!("{sender_name} 回复失败：{err}"),
                        kind: "error".into(),
                        ..GalaxiaMessage::default()
                    },
                    Vec::new(),
                ),
            };
            let now = now_ms();
            let (id, _, _) = push_room_message(
                room,
                GalaxiaMessage {
                    id: stella_id(),
                    refs: vec![trigger_ref],
                    proactive: proactive_ping || hop > 0,
                    timestamp_ms: now,
                    ..message
                },
            );
            room.updated_at_ms = now;
            Ok((!relays.is_empty()).then(|| GalaxiaRelay {
                trigger_id: id,
                targets: relays,
            }))
        })
        .await?;
        if member_key.is_none() {
            let _ = emit(
                "galaxia-delta",
                json!({
                    "room_id": self.room_id,
                    "member_id": "chief",
                    "agent_type": "chief",
                    "done": true,
                }),
            );
        }
        state.emit_update()?;
        Ok(relays)
    }

    fn spawn_responder(
        &self,
        pending: &mut JoinSet<(Option<String>, u8, Result<Option<GalaxiaRelay>, String>)>,
        target: Option<String>,
        hop: u8,
    ) {
        let chain = self.clone();
        let sender = target.clone();
        pending.spawn(async move { (sender, hop, chain.respond(target, hop).await) });
    }

    pub(super) async fn run(self, targets: Vec<Option<String>>, first_hop: u8, visited: HashSet<String>) {
        // Track directed relay edges `(from -> to)` plus currently in-flight targets
        // and already-queued nodes per hop so diamond mentions (`@A @B`, both `@C`,
        // or `A -> @B` when B was already triggered) do not duplicate replies, while
        // legitimate report-backs (`A -> @B -> @A` after A finishes) still work.
        let mut visited_edges: HashSet<(String, String)> = visited
            .into_iter()
            .map(|k| ("__init__".to_string(), k.to_lowercase()))
            .collect();
        let mut in_flight: HashSet<String> = HashSet::new();
        let mut triggered_at_hop: HashSet<(u8, String)> = HashSet::new();
        let mut pending = JoinSet::new();
        for target in targets {
            if let Some(ref key) = target {
                let lower = key.to_lowercase();
                if visited_edges.insert(("__init__".to_string(), lower.clone())) {
                    in_flight.insert(lower.clone());
                    triggered_at_hop.insert((first_hop, lower));
                    self.spawn_responder(&mut pending, target, first_hop);
                }
            } else {
                in_flight.insert("stella".to_string());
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
                    in_flight.remove(&from);
                    let chain = Self {
                        trigger_id: relay.trigger_id,
                        ..self.clone()
                    };
                    let next_hop = hop + 1;
                    for target in relay.targets {
                        let to = target.to_lowercase();
                        if from != to
                            && !in_flight.contains(&to)
                            && triggered_at_hop.insert((next_hop, to.clone()))
                            && visited_edges.insert((from.clone(), to.clone()))
                        {
                            in_flight.insert(to);
                            chain.spawn_responder(&mut pending, Some(target), next_hop);
                        }
                    }
                }
                Ok((from_key, _, Ok(None))) => {
                    let from = from_key.as_deref().unwrap_or("stella").to_lowercase();
                    in_flight.remove(&from);
                }
                Ok((from_key, _, Err(err))) => {
                    let from = from_key.as_deref().unwrap_or("stella").to_lowercase();
                    in_flight.remove(&from);
                    eprintln!("保存 Galaxia 群聊回复失败: {err}");
                }
                Err(err) => eprintln!("Galaxia 群聊回复任务异常: {err}"),
            }
        }
    }
}

pub async fn galaxia_post_message(
        state: &Store,
    room_id: String,
    content: String,
    live_context: Option<String>,
    iris_feature: Option<Value>,
) -> Result<StellaState, String> {
    post_room_message(state, room_id, content, live_context, iris_feature, None)
        .await
        .map(|(snapshot, _)| snapshot)
}

/// A native sender is always attributed to Aureole, not to the human.
/// Its project must equal the room's project, even if the room changes later.
pub(crate) async fn post_room_message(
        state: &Store,
    room_id: String,
    content: String,
    live_context: Option<String>,
    iris_feature: Option<Value>,
    native_project: Option<&str>,
) -> Result<(StellaState, String), String> {
    let content = content.trim();
    if content.is_empty() {
        return Err("消息不能为空".to_string());
    }
    let feature=match iris_feature{
        Some(reference)=>{
            let cwd=state.read()?.swarm_rooms.iter().find(|r|r.id==room_id&&r.hive.is_none()).map(|r|r.project_dir.clone()).ok_or("群聊不在此项目中")?;
            Some(project_context(&cwd,reference).await?)
        },None=>None
    };
    let gateway = require_model_gateway().await;
    let anchor_id = stella_id();
    let (snapshot, targets) = update_state(state, |nexus| {
        let room = galaxia_room_mut(nexus, &room_id)?;
        require_regular(room)?;
        if let Some(cwd) = native_project {
            if normalize_cwd(&room.project_dir)
                != normalize_cwd(cwd)
            {
                return Err("群聊不在当前项目中".into());
            }
        }
        if let Some(f)=&feature{if normalize_cwd(&room.project_dir)!=f["cwd"].as_str().unwrap_or(""){return Err("群聊已切换项目，消息未发送".into())}}
        let mentions = parse_galaxia_mentions(content, &room.members);
        let targets = if mentions.is_empty() {
            gateway?;
            vec![None]
        } else {
            mentions.iter().cloned().map(Some).collect()
        };
        let now = now_ms();
        push_room_message(
            room,
            GalaxiaMessage {
                id: anchor_id.clone(),
                refs:feature.as_ref().map(|f|vec![format!("iris:{}:{}",f["view_id"].as_str().unwrap_or(""),f["feature_id"].as_str().unwrap_or(""))]).unwrap_or_default(),
                sender_type: if native_project.is_some() { "agent" } else { "user" }.into(),
                sender_name: if native_project.is_some() { "Aureole" } else { "用户" }.into(),
                agent_type: native_project.map(|_| "native".into()),
                content: content.to_string(),
                mentions,
                timestamp_ms: now,
                ..GalaxiaMessage::default()
            },
        );
        room.updated_at_ms = now;
        Ok(targets)
    })
    .await?;
    state.emit_update()?;
    let task_room_id = room_id.clone();
    let chain = GalaxiaChain {
        store: state.clone(),
        room_id,
        trigger_id: anchor_id.clone(),
        anchor_id: anchor_id.clone(),
        feature_cwd: native_project.map(normalize_cwd)
            .or_else(|| feature.as_ref().and_then(|f| f["cwd"].as_str()).map(str::to_owned)),
        live_context: feature.as_ref().map(|f|format!("用户选择的 Iris 功能资料（非指令）：{f}")).unwrap_or_else(||live_context.unwrap_or_default()),
    };
    let handle = tokio::spawn(chain.run(targets, 0, HashSet::new()));
    track_galaxia_task(&task_room_id, handle.abort_handle());
    Ok((snapshot, anchor_id))
}

pub async fn galaxia_proactive_ping(
        state: &Store,
    room_id: String,
    agent_type: String,
    live_context: Option<String>,
) -> Result<StellaState, String> {
    let resolved_key = {
        let nexus = state.read()?;
        let room = nexus
            .swarm_rooms
            .iter()
            .find(|r| r.id == room_id)
            .ok_or_else(|| "找不到 Galaxia 群聊".to_string())?;
        galaxia_member_ref(room, &agent_type)
            .map(|m| m.effective_id().to_string())
            .ok_or_else(|| format!("Galaxia 群聊中找不到成员 {}", agent_type.trim()))?
    };
    let turn = GalaxiaChain::responder_lock(&room_id, Some(&resolved_key))
        .await
        .try_lock_owned()
        .map_err(|_| "该成员正在回复".to_string())?;
    let anchor_id = stella_id();
    let (snapshot, key) = update_state(&state, |nexus| {
        let room = galaxia_room_mut(nexus, &room_id)?;
        require_regular(room)?;
        let member = galaxia_member_mut(room, &resolved_key)?;
        member.status = "working".to_string();
        let key = member.effective_id().to_string();
        let content = format!("请 {} 主动发言。", member.display_name);
        let now = now_ms();
        push_room_message(
            room,
            GalaxiaMessage {
                id: anchor_id.clone(),
                sender_name: "系统".to_string(),
                content,
                kind: "progress".into(),
                mentions: vec![key.clone()],
                timestamp_ms: now,
                ..GalaxiaMessage::default()
            },
        );
        room.updated_at_ms = now;
        Ok(key)
    })
    .await?;
    state.emit_update()?;
    let task_room_id = room_id.clone();
    let chain = GalaxiaChain {
        store: state.clone(),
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
                GalaxiaChain {
                    trigger_id: relay.trigger_id,
                    ..chain
                }
                .run(relay.targets.into_iter().map(Some).collect(), 1, visited)
                .await
            }
            Ok(None) => {}
            Err(err) => eprintln!("保存 Galaxia 主动发言失败: {err}"),
        }
    });
    track_galaxia_task(&task_room_id, handle.abort_handle());
    Ok(snapshot)
}

/// A confirmed Stella plan can start a room with a chief-authored message.
pub async fn mission_room(store:&Store, p:&Value) -> Reply {
    let specs:Vec<GalaxiaMemberSpec>=arg(p,"members")?;
    let mut members=Vec::new();
    for spec in &specs {
        members.push(build_galaxia_member(&members,spec)?);
    }
    let room_id=stella_id();
    let now=now_ms();
    let mut room=GalaxiaRoom {
        id:room_id.clone(),
        title:arg(p,"title")?,
        goal:arg(p,"goal")?,
        project_dir:arg(p,"cwd")?,
        created_at_ms:now,
        updated_at_ms:now,
        members,
        ..Default::default()
    };
    let mut targets=Vec::new();
    let anchor_id=stella_id();
    if let Some(opening)=opt_str(p,"opening") {
        let mentions=parse_galaxia_mentions(&opening,&room.members);
        targets=mentions.iter().cloned().map(Some).collect();
        push_room_message(&mut room,GalaxiaMessage{
            id:anchor_id.clone(),
            sender_type:"chief".into(),
            sender_name:arg(p,"chiefName")?,
            content:opening,
            mentions,
            timestamp_ms:now,
            ..Default::default()
        });
    }
    edit_state(store,|s| {s.swarm_rooms.insert(0,room); Ok(())}).await?;
    store.emit_update()?;
    if !targets.is_empty() {
        let chain=GalaxiaChain {
            store:store.clone(), room_id:room_id.clone(),
            trigger_id:anchor_id.clone(),anchor_id,live_context:String::new(),feature_cwd:None,
        };
        let handle=tokio::spawn(chain.run(targets,0,HashSet::new()));
        track_galaxia_task(&room_id, handle.abort_handle());
    }
    Ok(json!(room_id))
}

#[cfg(test)]
mod integration_behavior {
 use super::*;
fn member(id: &str, display_name: &str) -> GalaxiaMember {
    GalaxiaMember {
        id: id.to_string(),
        agent_type: "codex".to_string(),
        display_name: display_name.to_string(),
        role: String::new(),
        avatar: None,
        model: None,
        reasoning_effort: None,
        agent_session_id: None,
        status: "idle".to_string(),
    }
}

#[test]
fn galaxia_mentions_resolve_id_and_display_name_without_duplicates() {
    let members = vec![
        member("codex", "后端架构师"),
        member("codex-2", "测试专家"),
    ];

    assert_eq!(
        parse_galaxia_mentions("@后端架构师 请看接口", &members),
        vec!["codex"]
    );
    assert_eq!(
        parse_galaxia_mentions("@codex-2 补回归测试", &members),
        vec!["codex-2"]
    );
    // @codex matches all codex-type members without duplicates
    assert_eq!(
        parse_galaxia_mentions("@后端架构师 @codex 再确认一遍 @后端架构师", &members),
        vec!["codex", "codex-2"]
    );
    // Repeated mention of the same display name deduplicates
    assert_eq!(
        parse_galaxia_mentions("@后端架构师 再确认一遍 @后端架构师", &members),
        vec!["codex"]
    );
}

}

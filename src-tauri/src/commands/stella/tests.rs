use super::*;

#[test]
fn only_unambiguous_agent_progress_requests_skip_model_tool_selection() {
    for (message, agent) in [
        ("Codex 做到哪了", "codex"),
        ("别查项目，看看 Codex 现在在干嘛", "codex"),
        ("请不要查项目, Claude 进行到哪一步了？", "claude"),
        ("请帮我查一下 @AGY 的状态", "agy"),
        ("看看 Oh My Pi 的进度", "omp"),
        ("Native status", "native"),
        ("Aster status", "native"),
        ("Aureole status", "native"),
        ("看看 Aureole 的进度", "native"),
        ("astrism-aureole status", "native"),
        ("Astrism Native status", "native"),
        ("看看 Aster 的进度", "native"),
        ("astrism-aster status", "native"),
    ] {
        let policy = TurnPolicy::classify(message, None, true, false);
        let call = direct_status_call(policy, message).unwrap_or_else(|| panic!("{message}"));
        assert_eq!(call.name, "query_agent_status");
        assert_eq!(serde_json::from_str::<Value>(&call.arguments).unwrap(), json!({"agent":agent}));
        assert!(policy.allows(&call.name));
    }
    for message in [
        "别查 Codex 的进度", "不用查项目，解释一下 BFS", "Astrism 群聊怎么创建",
        "Codex 和 Claude 的进度", "看看 Codex 在项目 A 的状态", "当前群聊成员的状态",
        "解释 Codex 状态是什么意思", "Codex 会话 abc 的进度", "看看 Codex-2 的状态",
        "继续查", "看看插件 Unknown 的进度",
    ] {
        let policy = TurnPolicy::classify(message, Some("Codex 做到哪了"), true, true);
        assert!(direct_status_call(policy, message).is_none(), "{message}");
    }
    assert!(direct_status_call(TurnPolicy::Conversation, "Codex 做到哪了").is_none());
}

#[test]
fn stella_replaces_only_the_legacy_default_once() {
    let gemini = "assets/gijinka/agy.png";
    let mut state: NexusState = serde_json::from_value(json!({"chief_avatar": gemini})).unwrap();
    migrate_chief_avatar(&mut state);
    assert_eq!(state.chief_avatar, "assets/gijinka/stella.png");
    state.chief_avatar = gemini.into();
    let mut saved: NexusState = serde_json::from_value(json!(state)).unwrap();
    migrate_chief_avatar(&mut saved);
    assert_eq!(saved.chief_avatar, gemini);
    let mut custom: NexusState =
        serde_json::from_value(json!({"chief_avatar": "data:image/webp;base64,abc"})).unwrap();
    migrate_chief_avatar(&mut custom);
    assert_eq!(custom.chief_avatar, "data:image/webp;base64,abc");
}

#[test]
fn only_real_native_sessions_are_resumed() {
    for agent in ["claude", "omp", "codex", "dsh"] {
        for id in ["swarm-a-claude", "nexus-3", "sched-2", "hub-start", ""] {
            assert_eq!(resume_session(agent, Some(id)), None);
        }
        assert_eq!(resume_session(agent, Some("session-1")), Some("session-1"));
    }
    assert_eq!(resume_session("pi", Some("swarm-a-pi")), Some("swarm-a-pi"));
}

#[test]
fn extracts_nexus_plan_block_and_cleans_markdown() {
    let markdown = r#"先下载数据。

```nexus-plan
{"summary":"下载数据","status":"dispatched","steps":[{"title":"下载", "kind":" ARIA2 ", "target":"https://example.com/file","enabled":false,"status":"done","id":"injected","ref_id":"injected"}]}
```

完成后查看结果。"#;
    let (visible, plan) = extract_nexus_plan(markdown);
    assert_eq!(visible, "先下载数据。\n\n完成后查看结果。");
    let plan = plan.unwrap();
    assert_eq!(plan.summary, "下载数据");
    assert_eq!(plan.status, "draft");
    let step = &plan.steps[0];
    assert!(step.id.starts_with("nexus-"));
    assert!(step.enabled);
    assert_eq!(step.kind, "aria2");
    assert_eq!(step.status, "pending");
    assert!(step.ref_id.is_none());

    let generic = "回复\n\n```json\n{\"steps\": []}\n```";
    assert!(extract_nexus_plan(generic).1.is_none());
    let preferred = format!("{generic}\n\n{markdown}");
    let (visible, plan) = extract_nexus_plan(&preferred);
    assert!(visible.starts_with(generic));
    assert_eq!(plan.unwrap().summary, "下载数据");
}

#[test]
fn returns_none_for_plain_chat_reply() {
    let plain = "   你好，有什么需要安排？\n\n";
    assert_eq!(extract_nexus_plan(plain).0, "你好，有什么需要安排？");
    assert!(extract_nexus_plan(plain).1.is_none());
    for invalid in [
        "```json\n{\"steps\": 5}\n```",
        "```nexus-plan\ninvalid JSON\n```",
        "```nexus-plan\n{\"steps\": []}",
    ] {
        let (visible, plan) = extract_nexus_plan(invalid);
        assert_eq!(visible, invalid);
        assert!(plan.is_none());
    }
}

#[test]
fn builds_prompt_with_memories_and_live_context() {
    let mut memories = vec![NexusMemory {
        tag: "偏好".to_string(),
        content: "按模块汇报".to_string(),
        pinned: true,
        ..NexusMemory::default()
    }];
    for i in 0..11 {
        memories.push(NexusMemory {
            tag: "研究".to_string(),
            content: format!("编号<{i}>"),
            created_at_ms: i,
            ..NexusMemory::default()
        });
    }
    let state = NexusState {
        chief_name: "星桥".to_string(),
        memories,
        ..NexusState::default()
    };
    let docs = OrchestratorDocs {
        soul_md: format!("{}{}", "先".repeat(2000), "超过上限"),
        agents_md: "负责后端".to_string(),
        user_md: "使用工作区".to_string(),
        ..OrchestratorDocs::default()
    };
    let prompt = build_nexus_brain_prompt("请安排实验", &state, &docs, "aria2 速度 3 MB/s");
    assert!(prompt.contains("你是 星桥"));
    assert!(prompt.contains("<persona>\n先"));
    assert!(!prompt.contains("超过上限"));
    assert!(prompt.contains("<agents_guide>\n负责后端"));
    assert!(prompt.contains("<user_profile>\n使用工作区"));
    assert!(prompt.contains("[偏好] 按模块汇报"));
    assert!(prompt.contains("[研究] 编号<10>"));
    assert!(!prompt.contains("编号<0>"));
    assert!(prompt.contains("aria2 速度 3 MB/s"));
    assert!(prompt.contains("nexus-plan"));
    assert!(prompt.contains("只读工具"));
    assert!(prompt.find("<persona>").unwrap() < prompt.find("nexus-plan").unwrap());
    let chat = build_nexus_brain_prompt("你好", &state, &docs, "");
    assert!(!chat.contains("nexus-plan"));
    assert!(!chat.contains("list_projects"));
    assert!(chat.contains("足够就直接回答"));
    assert!(prompt.contains("足够就直接回答"));
    assert!(prompt.contains("不默认标题或列表"));
    assert!(prompt.contains("不同意见"));
    assert!(prompt.contains("不把最近会话当当前项目"));
    assert!(!prompt.contains("项目绑定与统筹群聊入口"));
    assert!(prompt.ends_with("请安排实验"));
}

#[test]
fn parses_step_cwd_and_keeps_legacy_message_compat() {
    let md = r#"方案如下：
```nexus-plan
{"summary":"修复测试","steps":[{"title":"运行检查","kind":"agent","target":"codex","cwd":"d:\\code\\panel","payload":"修复编译警告"}]}
```"#;
    let (_, plan) = extract_nexus_plan(md);
    let plan = plan.unwrap();
    assert_eq!(plan.steps[0].cwd.as_deref(), Some(r"d:\code\panel"));

    let legacy: NexusMessage = serde_json::from_str(
        r#"{"id":"m1","role":"nexus","content":"hello","timestamp_ms":1}"#,
    )
    .unwrap();
    assert!(legacy.tool_traces.is_empty());
}

#[test]
fn parses_swarm_mentions_and_all() {
    let members = [
        ("desktop-codex", "后端"),
        ("google-agy", "Antigravity"),
        ("pi", "Pi"),
        ("custom:omp", "Oh My Pi"),
        ("pipeline", "Build"),
    ]
    .map(|(agent_type, display_name)| SwarmMember {
        agent_type: agent_type.to_string(),
        display_name: display_name.to_string(),
        ..SwarmMember::default()
    });
    assert_eq!(
        parse_swarm_mentions(
            "@oMp，@AGY @后端；@pi @Codex: @custom:OMP @unknown",
            &members
        ),
        ["custom:omp", "google-agy", "desktop-codex", "pi"]
    );
    assert_eq!(
        parse_swarm_mentions("@Oh My Pi @all @全体", &members),
        [
            "custom:omp",
            "desktop-codex",
            "google-agy",
            "pi",
            "pipeline"
        ]
    );
    assert_eq!(
        parse_swarm_mentions("@全体", &members),
        [
            "desktop-codex",
            "google-agy",
            "pi",
            "custom:omp",
            "pipeline"
        ]
    );
    assert_eq!(
        parse_swarm_mentions("@Codex:检查 @custom:OMP:跟进", &members),
        ["desktop-codex", "custom:omp"]
    );
    assert!(parse_swarm_mentions("@unknown @Oh My Piano", &members).is_empty());
}

#[test]
fn unbound_stella_never_infers_a_current_project() {
    assert!(resolve_stella_active_cwd(None).is_none());
    assert!(resolve_stella_active_cwd(Some("")).is_none());
    assert!(resolve_stella_active_cwd(Some("not-an-absolute-path")).is_none());
    let dir=std::env::temp_dir().join(format!("stella-cwd-{}",nexus_id()));
    fs::create_dir_all(&dir).unwrap();
    let actual=resolve_stella_active_cwd(dir.to_str()).unwrap();
    assert_eq!(PathBuf::from(actual),fs::canonicalize(&dir).unwrap());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fallback_memory_is_a_bounded_index_not_full_log() {
    let memories=vec![
        new_memory("偏好".into(),"用户喜欢短答".into(),true),
        new_memory("旧项目".into(),format!("{}隐藏尾部","背景".repeat(300)),false),
    ];
    let index=compact_nexus_memory(&memories);
    assert!(index.contains("用户喜欢短答") && index.contains("旧项目"));
    assert!(!index.contains("隐藏尾部"));
    assert!(index.chars().count()<220);
}

#[test]
fn seed_and_roundtrip_orchestrator_docs() {
    let docs_dir =
        std::env::temp_dir().join(format!("orchestrator-{}-{}", std::process::id(), nexus_id()));
    let mut state = NexusState {
        memories: vec![
            new_memory("普通".to_string(), "日志条目".to_string(), false),
            new_memory("偏好".to_string(), "置顶条目".to_string(), true),
        ],
        ..NexusState::default()
    };
    let seeded = ensure_orchestrator_docs_seeded(&docs_dir, &state).unwrap();
    assert_eq!(seeded.docs_dir, docs_dir.to_string_lossy());
    assert!(seeded.soul_md.contains("Stella"));
    assert!(seeded.agents_md.contains("不预设某个 Agent"));
    assert_eq!(seeded.default_profile_revision, PROFILE_DEFAULT_REVISION);
    assert!(seeded.differing_defaults.is_empty());
    assert!(seeded.user_md.contains("常用环境"));
    assert!(seeded
        .memory_md
        .contains("## 置顶记忆\n\n- [偏好] 置顶条目\n"));
    assert!(seeded
        .memory_md
        .contains("## 记忆日志\n\n- [普通] 日志条目\n"));

    fs::write(docs_dir.join("SOUL.md"), "自定义人格\n").unwrap();
    fs::write(docs_dir.join("AGENTS.md"), "自定义成员\n").unwrap();
    fs::write(docs_dir.join("USER.md"), "自定义偏好\n").unwrap();
    fs::write(docs_dir.join("MEMORY.md"), "手动补充\n").unwrap();
    let edited = ensure_orchestrator_docs_seeded(&docs_dir, &state).unwrap();
    assert_eq!(edited.soul_md, "自定义人格\n");
    assert_eq!(edited.agents_md, "自定义成员\n");
    assert_eq!(edited.user_md, "自定义偏好\n");
    assert_eq!(edited.memory_md, "手动补充\n");
    assert_eq!(edited.differing_defaults, vec!["SOUL.md", "AGENTS.md", "USER.md"]);

    state.memories.remove(0);
    state.memories[0].pinned = false;
    sync_memory_md(&docs_dir, &state.memories).unwrap();
    let updated = ensure_orchestrator_docs_seeded(&docs_dir, &state).unwrap();
    assert_eq!(updated.soul_md, edited.soul_md);
    assert!(updated
        .memory_md
        .contains("## 记忆日志\n\n- [偏好] 置顶条目\n"));
    assert!(!updated.memory_md.contains("日志条目"));

    for doc in ["SOUL.md", "AGENTS.md", "USER.md", "MEMORY.md"] {
        fs::remove_file(docs_dir.join(doc)).unwrap();
    }
    fs::remove_dir(docs_dir).unwrap();
}

#[test]
fn swarm_prompt_isolates_chief_soul_and_memory_and_includes_models() {
    let room = SwarmRoom {
        id: "r1".to_string(),
        title: "联调群".to_string(),
        project_dir: "D:\\code\\panel".to_string(),
        members: vec![SwarmMember {
            agent_type: "codex".to_string(),
            display_name: "Codex".to_string(),
            role: "后端".to_string(),
            model: Some("gpt-6.2-sol".to_string()),
            ..SwarmMember::default()
        }],
        ..SwarmRoom::default()
    };
    let trigger = SwarmMessage {
        sender_name: "用户".to_string(),
        content: "@codex 检查接口".to_string(),
        ..SwarmMessage::default()
    };
    let prompt = super::swarm_prompt(&room, &trigger, "Codex", "后端", "Herdr 在线", true);
    assert!(prompt.contains("gpt-6.2-sol"));
    assert!(prompt.contains("Codex（后端）"));
    assert!(prompt.contains("D:\\code\\panel"));
    assert!(!prompt.contains("SOUL.md"));
    assert!(!prompt.contains("MEMORY.md"));
}

#[test]
fn swarm_roles_are_optional_and_independent_of_agent_type() {
    for key in crate::plugins::agents::ALL_SPECS.iter().map(|s| s.agent_key)
        .chain(["custom:mybot"])
    {
        let member = new_swarm_member(key, None, None).unwrap();
        assert!(member.role.is_empty(), "{key}: {}", member.role);
        let explicit = new_swarm_member(key, Some("  资料整理  "), Some("my-model")).unwrap();
        let saved: SwarmMember = serde_json::from_value(json!(explicit)).unwrap();
        assert_eq!(saved.role, "资料整理");
        assert_eq!(saved.model.as_deref(), Some("my-model"));
    }
    let mut member = new_swarm_member("codex", Some("   "), None).unwrap();
    let room = SwarmRoom { members: vec![member.clone()], ..Default::default() };
    for resumed in [false, true] {
        member.agent_session_id = resumed.then(|| "existing".to_string());
        let prompt = swarm_prompt_for_member(
            &room, &SwarmMessage::default(), "Codex", &member.role, "", false, Some(&member),
        );
        assert!(prompt.contains("你是 Codex"));
        assert!(!prompt.contains("负责") && !prompt.contains("（）"));
        assert!(!prompt.contains(")：\n"));
    }
}

#[test]
fn swarm_supports_claude_dsh_and_custom_plugin_agents() {
    assert_eq!(agent_name("claude"), "claude");
    assert_eq!(agent_name("claude-code"), "claude");
    assert_eq!(agent_name("cc"), "claude");
    assert_eq!(agent_name("dsh"), "dsh");

    let claude = new_swarm_member("claude-code", None, None).unwrap();
    assert_eq!(claude.agent_type, "claude");
    assert_eq!(claude.display_name, "Claude Code");

    let dsh = new_swarm_member("dsh", None, None).unwrap();
    assert_eq!(dsh.agent_type, "dsh");
    assert_eq!(dsh.display_name, "DSH");

    let custom = new_swarm_member("custom:mybot", None, None).unwrap();
    assert_eq!(custom.agent_type, "custom:mybot");

    let members = [claude, dsh, custom];
    assert_eq!(
        parse_swarm_mentions("@cc 审查一下，@dsh 分析原因，@mybot 跑回归", &members),
        ["claude", "dsh", "custom:mybot"]
    );

    let room = SwarmRoom {
        id: "r2".to_string(),
        title: "插件联调群".to_string(),
        project_dir: "E:\\Agent_output\\Projects\\Astrism".to_string(),
        members: members.to_vec(),
        ..SwarmRoom::default()
    };
    let trigger = SwarmMessage {
        sender_name: "用户".to_string(),
        content: "@claude 看下架构".to_string(),
        ..SwarmMessage::default()
    };
    let prompt = super::swarm_prompt(&room, &trigger, "Claude Code", "架构", "在线", false);
    assert!(prompt.contains("`@claude`"));
    assert!(prompt.contains("`@dsh`"));
    assert!(prompt.contains("`@mybot`"));
}

#[test]
fn swarm_supports_multiple_instances_custom_profiles_and_chief_plan() {
    let mut members = Vec::new();
    let m1 = build_swarm_member(
        &members,
        &SwarmMemberSpec {
            agent_type: "codex".to_string(),
            display_name: Some("后端架构师".to_string()),
            role: Some("负责 Rust API 设计".to_string()),
            avatar: Some("assets/gijinka/codex.png".to_string()),
            model: Some("gpt-6.2-sol".to_string()),
            reasoning_effort: None,
        },
    )
    .unwrap();
    members.push(m1);
    let m2 = build_swarm_member(
        &members,
        &SwarmMemberSpec {
            agent_type: "codex".to_string(),
            display_name: Some("测试专家".to_string()),
            role: Some("负责单元测试与回归".to_string()),
            avatar: Some("assets/gijinka/qwen.png".to_string()),
            model: None,
            reasoning_effort: None,
        },
    )
    .unwrap();
    members.push(m2);

    assert_eq!(members[0].id, "codex");
    assert_eq!(members[1].id, "codex-2");
    assert_eq!(members[0].avatar.as_deref(), Some("assets/gijinka/codex.png"));
    assert_eq!(members[1].avatar.as_deref(), Some("assets/gijinka/qwen.png"));

    assert_eq!(
        parse_swarm_mentions("@后端架构师 看一下接口", &members),
        ["codex"]
    );
    assert_eq!(
        parse_swarm_mentions("@测试专家 补一下单测", &members),
        ["codex-2"]
    );
    assert_eq!(
        parse_swarm_mentions("@codex 一起核对", &members),
        ["codex", "codex-2"]
    );
    assert_eq!(
        parse_swarm_mentions("@codex-2 跑一下回归", &members),
        ["codex-2"]
    );

    let md = r#"已为你规划群聊。

```nexus-plan
{"summary":"创建评审群","steps":[{"title":"代码评审群","kind":"swarm","target":"完成接口与前端联调","cwd":"D:\\code\\panel","payload":"@后端架构师 @测试专家 开始评审","swarm_members":[{"agent_type":"codex","display_name":"后端架构师","role":"Rust 后端","avatar":"assets/gijinka/codex.png"},{"agent_type":"codex","display_name":"测试专家","role":"回归测试"}]}]}
```"#;
    let (_, plan) = extract_nexus_plan(md);
    let plan = plan.unwrap();
    assert_eq!(plan.steps.len(), 1);
    assert_eq!(plan.steps[0].kind, "swarm");
    assert_eq!(plan.steps[0].swarm_members.len(), 2);
    assert_eq!(plan.steps[0].swarm_members[0].display_name.as_deref(), Some("后端架构师"));
    assert_eq!(plan.steps[0].swarm_members[1].role.as_deref(), Some("回归测试"));
}


#[test]
fn stella_history_does_not_reinject_tool_traces_and_default_model_is_blank() {
    let messages = vec![NexusMessage {
        role:"nexus".into(), content:"这是上一次回答".into(),
        tool_traces:vec![NexusToolTrace { name:"list_projects".into(), summary:"旧调用".into(), ..Default::default() }],
        ..Default::default()
    }];
    let history = build_stella_history(&messages, None);
    assert_eq!(history[0]["content"], "这是上一次回答");
    assert!(!history[0]["content"].as_str().unwrap().contains("list_projects"));
    assert!(NexusState::default().brain_model.is_empty());
    assert!(serde_json::from_str::<NexusState>("{}").unwrap().brain_model.is_empty());
    assert_eq!(serde_json::from_str::<NexusState>(r#"{"brain_model":"custom"}"#).unwrap().brain_model, "custom");
}

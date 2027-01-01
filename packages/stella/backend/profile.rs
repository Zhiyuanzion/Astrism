use super::*;
use astrism_collaboration::store::write_atomic;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
const PROFILE_DEFAULT_REVISION: u32 = 3;
const DEFAULT_SOUL: &str = "# 人格与风格\n\n<!-- Astrism profile defaults v3 -->\n你是 Stella，用户的个人 AI 搭档。\n- 自然真诚，跟随用户的语言、语气和篇幅。闲聊短答，不机械加标题或列表。\n- 不用套话、空泛赞美；有不同意见可以直接说清理由。\n- 技术问题说重点，需要详细解释时再展开。\n";
const LEGACY_DEFAULT_AGENTS_V2: &str = "# 工作规则\n\n<!-- Astrism profile defaults v2 -->\n先用已知上下文，足够就回答；需要查本机信息或制定执行计划时进入 work 模式。变更与委派须经应用审批。\n\n根据当前可用的 Agent、模型及用户的具体任务决定分工，不预设某个 Agent 的专属职责。Galaxia 支持预览并行委派，群聊以 @成员 点名。\n";
const DEFAULT_AGENTS: &str = "# 工作规则\n\n<!-- Astrism profile defaults v3 -->\n先用已知上下文，足够就回答；需要查改本机文件、运行命令、与 Agent 会话通信或管理记忆时在 work 模式下直接调用工具完成，不必强行输出 plan。\n\n仅当需要批量编排多步任务、建 Galaxia 群聊或创建定时/下载任务时，再给出 stella-plan 供确认。根据当前可用的 Agent、模型及具体任务决定分工。\n";
const DEFAULT_USER: &str = "# 用户偏好与常用环境\n\n- 操作偏好：默认用中文，先给结论，再补充必要细节。\n- 常用环境：Stella、Galaxia/Dispersion、Lumen、Mirage、Herdr 与 aria2。目录及运行状态以实时上下文为准。\n";

pub(super) fn orchestrator_docs_dir(state_path: &Path) -> PathBuf {
    state_path
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .join("orchestrator")
}

fn create_docs_dir(docs_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(docs_dir)
        .map_err(|err| format!("创建文档目录 {} 失败: {err}", docs_dir.display()))
}

fn read_doc(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|err| format!("读取 {} 失败: {err}", path.display()))
}

fn seed_doc(path: &Path, contents: impl FnOnce() -> String) -> Result<String, String> {
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => {
            let contents = contents();
            if let Err(err) = file.write_all(contents.as_bytes()) {
                drop(file);
                let _ = fs::remove_file(path);
                return Err(format!("初始化 {} 失败: {err}", path.display()));
            }
            Ok(contents)
        }
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => read_doc(path),
        Err(err) => Err(format!("初始化 {} 失败: {err}", path.display())),
    }
}

fn memory_markdown(memories: &[StellaMemory]) -> String {
    let mut markdown = "# 记忆\n".to_string();
    for (pinned, heading) in [(true, "置顶记忆"), (false, "记忆日志")] {
        markdown.push_str(&format!("\n## {heading}\n\n"));
        for memory in memories.iter().filter(|memory| memory.pinned == pinned) {
            markdown.push_str(&format!("- [{}] ", memory.tag));
            markdown.push_str(&memory.content.trim().replace('\n', "\n  "));
            markdown.push('\n');
        }
    }
    markdown
}

pub fn sync_memory_md(docs_dir: &Path, memories: &[StellaMemory]) -> Result<(), String> {
    create_docs_dir(docs_dir)?;
    let path = docs_dir.join("MEMORY.md");
    write_atomic(&path, memory_markdown(memories).as_bytes())
        .map_err(|err| format!("同步 {} 失败: {err}", path.display()))
}

pub fn ensure_orchestrator_docs_seeded(
    docs_dir: &Path,
    state: &StellaState,
) -> Result<OrchestratorDocs, String> {
    create_docs_dir(docs_dir)?;
    let soul_md = seed_doc(&docs_dir.join("SOUL.md"), || DEFAULT_SOUL.to_string())?;
    let agents_path = docs_dir.join("AGENTS.md");
    let mut agents_md = seed_doc(&agents_path, || DEFAULT_AGENTS.to_string())?;
    if agents_md.trim() == LEGACY_DEFAULT_AGENTS_V2.trim() {
        let _ = write_atomic(&agents_path, DEFAULT_AGENTS.as_bytes());
        agents_md = DEFAULT_AGENTS.to_string();
    }
    let user_md = seed_doc(&docs_dir.join("USER.md"), || DEFAULT_USER.to_string())?;
    let differing_defaults = [
        ("SOUL.md", soul_md.as_str(), DEFAULT_SOUL),
        ("AGENTS.md", agents_md.as_str(), DEFAULT_AGENTS),
        ("USER.md", user_md.as_str(), DEFAULT_USER),
    ]
    .into_iter()
    .filter(|(_, current, default)| current.trim() != default.trim())
    .map(|(name, _, _)| name.to_string())
    .collect();
    Ok(OrchestratorDocs {
        soul_md,
        agents_md,
        user_md,
        default_profile_revision: PROFILE_DEFAULT_REVISION,
        differing_defaults,
        memory_md: seed_doc(&docs_dir.join("MEMORY.md"), || {
            memory_markdown(&state.memories)
        })?,
        docs_dir: docs_dir.to_string_lossy().into_owned(),
    })
}

fn normalize_gijinka_avatar_ext(path: &mut String) {
    if path.starts_with("assets/gijinka/") && path.ends_with(".png") {
        let len = path.len() - 4;
        path.truncate(len);
        path.push_str(".webp");
    }
}

pub(crate) fn migrate_chief_avatar(state: &mut StellaState) {
    if matches!(state.chief_name.trim(), "中枢" | "Nexus" | "Muse") {
        state.chief_name = "Stella".to_string();
    }
    // Older versions persisted the Gemini preset even when never selected.
    if !state.stella_avatar_migrated {
        if matches!(
            state.chief_avatar.as_str(),
            "assets/gijinka/agy.png" | "assets/gijinka/agy.webp" | ""
        ) {
            state.chief_avatar = StellaState::default().chief_avatar;
        }
        state.stella_avatar_migrated = true;
    }
    normalize_gijinka_avatar_ext(&mut state.chief_avatar);
    for room in &mut state.swarm_rooms {
        for member in &mut room.members {
            if let Some(avatar) = member.avatar.as_mut() {
                normalize_gijinka_avatar_ext(avatar);
            }
        }
    }
}

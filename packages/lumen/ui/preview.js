// Persistent browser-only memo for previews without a Tauri backend.
const STORAGE_KEY = "astrism.lumen.preview.v2";
function load() {
  try { return JSON.parse(localStorage.getItem(STORAGE_KEY)) || {}; }
  catch { return {}; }
}

export function preview(command, params = {}) {
  const store = load();
  const cwd = params.cwd || store.current || "d:/code/panel";
  const projects = store.projects ||= {};
  const p = Object.hasOwn(projects, cwd) ? projects[cwd] : (projects[cwd] = {
    cwd, project_status: { summary: "" }, user_requirements: [], sessions: {}, edit_attribution: [],
  });
  const projectState = () => {
    const { sessions, ...data } = p;
    return data;
  };
  if (command === "listProjects") return { projects: Object.values(projects).map(({cwd}) => ({cwd})) };
  const scoped = command.includes("Session");
  const sid = params.session_id;
  if (scoped && !sid) throw Error("缺少会话 ID");
  const s = scoped && (Object.hasOwn(p.sessions,sid) ? p.sessions[sid] : (p.sessions[sid] = {
    session_id: sid, cwd, summary: "", requirements: [], edit_attribution: [],
  }));
  const requirements = scoped ? s.requirements : p.user_requirements;
  switch (command) {
    case "getState": case "refreshProject": return projectState();
    case "getSessionState": return s;
    case "setSummary": p.project_status.summary = params.summary.trim(); break;
    case "setSessionSummary": s.summary = params.summary.trim(); break;
    case "upsertRequirement": case "upsertSessionRequirement": {
      const title = params.title?.trim();
      if (!title) throw Error("需求标题不能为空");
      const existing = requirements.find(r => r.id === params.id);
      const requirement = existing || { id: params.id || crypto.randomUUID(), status: "active", detail: "" };
      Object.assign(requirement, { title, updated_at_ms: Date.now() });
      if (params.status) requirement.status = params.status;
      if (params.detail != null) requirement.detail = params.detail.trim();
      if (!existing) requirements.unshift(requirement);
      break;
    }
    case "deleteRequirement": case "deleteSessionRequirement": {
      const pos = requirements.findIndex(r => r.id === params.id);
      if (pos !== -1) requirements.splice(pos, 1);
      break;
    }
    default: throw Error("预览不支持此命令：" + command);
  }
  store.current = cwd;
  localStorage.setItem(STORAGE_KEY, JSON.stringify(store));
  return scoped ? s : projectState();
}

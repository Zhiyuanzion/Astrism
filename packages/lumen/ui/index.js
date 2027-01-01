// Hub Plugin API v2 headless entry for dual-layer Lumen state system.

function normalizeTrailArg(arg) {
  return typeof arg === "string" ? { cwd: arg } : arg || {};
}

function normalizeSessionArg(sessionIdOrParams, cwd) {
  if (typeof sessionIdOrParams === "string") {
    return cwd ? { session_id: sessionIdOrParams, cwd } : { session_id: sessionIdOrParams };
  }
  return sessionIdOrParams || {};
}

export async function activate(ctx) {
  let cachedState = {
    cwd: "",
    project_status: { branch: "", dirty_files: [], recent_commits: [], summary: "" },
    user_requirements: [],
    work_trail: [],
    stats: {},
  };

  let synthesisError = "";

  const applySnapshot = (payload) => {
    if (!payload || typeof payload !== "object") return;
    cachedState = { ...cachedState, ...payload };
    if (payload.synthesis_error) synthesisError = String(payload.synthesis_error);
    const loadError = payload.load_error ?? cachedState.load_error ?? "";
    if (synthesisError || loadError) {
      ctx.status("error", String(loadError || synthesisError).slice(0, 200));
      ctx.changed();
      return;
    }
    const branch = cachedState.project_status?.branch || "";
    const activeReqs = (cachedState.user_requirements || []).filter((r) => r.status === "active").length;
    const dirty = (cachedState.project_status?.dirty_files || []).length;
    const summaryParts = [];
    if (branch) summaryParts.push(branch);
    if (dirty > 0) summaryParts.push(`${dirty} 改动`);
    if (activeReqs > 0) summaryParts.push(`${activeReqs} 需求`);
    ctx.status("active", summaryParts.join(" · ") || "双层状态就绪");
    ctx.changed();
  };

  const refresh = async (cwd) => {
    try {
      const next = await ctx.call("getState", cwd ? { cwd } : {});
      applySnapshot(next);
      return next;
    } catch (err) {
      ctx.status("error", `读取 Lumen 状态失败：${String(err?.message || err)}`);
      ctx.changed();
      return cachedState;
    }
  };

  const refreshProject = async (cwd) => {
    const next = await ctx.call("refreshProject", cwd ? { cwd } : {});
    applySnapshot(next);
    return next;
  };

  const upsertRequirement = async (params) => {
    const next = await ctx.call("upsertRequirement", params || {});
    applySnapshot(next);
    return next;
  };

  const deleteRequirement = async (params) => {
    const next = await ctx.call("deleteRequirement", params || {});
    applySnapshot(next);
    return next;
  };

  const setSummary = async (params) => {
    const next = await ctx.call("setSummary", params || {});
    applySnapshot(next);
    return next;
  };

  const recordTrail = async (params) => {
    const next = await ctx.call("recordTrail", params || {});
    applySnapshot(next);
    return next;
  };

  const clearTrail = async (cwdOrParams) => {
    const next = await ctx.call("clearTrail", normalizeTrailArg(cwdOrParams));
    applySnapshot(next);
    return next;
  };

  const synthesizeProject = async (cwd, force = false) => {
    const params = typeof cwd === "object" && cwd !== null ? cwd : { ...(cwd ? { cwd } : {}), force: Boolean(force) };
    const next = await ctx.call("synthesizeProject", params);
    synthesisError = "";
    applySnapshot(next);
    return next;
  };

  const synthesizeSession = async (sessionId, cwd, messages, force = false) => {
    const params =
      typeof sessionId === "object" && sessionId !== null
        ? sessionId
        : {
            session_id: String(sessionId || ""),
            ...(cwd ? { cwd: String(cwd) } : {}),
            ...(Array.isArray(messages) ? { messages } : {}),
            force: Boolean(force),
          };
    const next = await ctx.call("synthesizeSession", params);
    synthesisError = "";
    return next;
  };

  ctx.commands.register("refresh", "刷新当前项目 Lumen 状态", () => refreshProject());
  ctx.commands.register("settings", "配置 Lumen", () => ctx.settings.open());

  ctx.search((query) => {
    const q = query.toLowerCase();
    const hits = [];
    for (const req of cachedState.user_requirements || []) {
      const hay = `${req.title} ${req.detail} ${req.status}`.toLowerCase();
      if (hay.includes(q)) {
        hits.push({
          kind: "Lumen 需求",
          title: String(req.title || "").slice(0, 64),
          sub: `${req.status === "done" ? "已完成" : req.status === "paused" ? "已暂停" : "进行中"} · ${cachedState.cwd || "当前项目"}`,
          run: () => ctx.settings.open(),
        });
      }
      if (hits.length >= 8) break;
    }
    for (const ev of cachedState.work_trail || []) {
      const hay = `${ev.kind} ${ev.actor} ${ev.title} ${ev.detail} ${(ev.files || []).join(" ")}`.toLowerCase();
      if (hay.includes(q)) {
        hits.push({
          kind: "Lumen 轨迹",
          title: String(ev.title || "").slice(0, 64),
          sub: `${ev.kind} · ${ev.actor}`,
          run: () => ctx.settings.open(),
        });
      }
      if (hits.length >= 14) break;
    }
    return hits;
  });

  ctx.services.provide("lumen", {
    getState: (cwd) => ctx.call("getState", cwd ? { cwd } : {}),
    refreshProject,
    upsertRequirement,
    deleteRequirement,
    setSummary,
    recordTrail,
    clearTrail,
    synthesizeProject,
    listProjects: () => ctx.call("listProjects", {}),
    getSessionState: (sessionId, cwd) => ctx.call("getSessionState", normalizeSessionArg(sessionId, cwd)),
    setSessionGoal: (params) => ctx.call("setSessionGoal", params || {}),
    upsertSessionRequirement: (params) => ctx.call("upsertSessionRequirement", params || {}),
    deleteSessionRequirement: (params) => ctx.call("deleteSessionRequirement", params || {}),
    recordSessionTrail: (params) => ctx.call("recordSessionTrail", params || {}),
    clearSessionTrail: (sessionId, cwd) =>
      ctx.call("clearSessionTrail", normalizeSessionArg(sessionId, cwd)),
    synthesizeSession,
    getFillMode: () => cachedState.settings?.fill_mode || "agent",
    openSettings: () => ctx.settings.open(),
  });

  ctx.settings.onChange(() => {
    void refresh();
  });

  await ctx.onNative("lumen-updated", (payload) => {
    if (payload && typeof payload === "object" && payload.synthesis_error) {
      applySnapshot(payload);
      return;
    }
    if (payload && typeof payload === "object" && payload.session_id && !payload.project_status) {
      return;
    }
    if (payload && typeof payload === "object" && payload.project_status) {
      if (!cachedState.cwd || payload.cwd === cachedState.cwd) {
        applySnapshot(payload);
        return;
      }
    }
    void refresh();
  });

  await refresh();

  return {
    refresh: () => refresh(),
    poll: 30_000,
  };
}

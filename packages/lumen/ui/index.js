// Lumen exposes project and session memos through the same plugin service.
export async function activate(ctx) {
  let current;
  function publish(state) {
    current = state;
    const count = (state.user_requirements || []).filter(r => r.status === "active").length;
    ctx.status("active", count ? `${count} 项进行中的需求` : "就绪");
    ctx.changed();
    return state;
  }
  const project = (command, params = {}) => ctx.call(command, params).then(publish);
  const getState = cwd => project("getState", cwd ? { cwd } : {});
  const refreshProject = cwd => project("refreshProject", cwd ? { cwd } : {});
  const refresh = async () => {
    try { return await getState(current?.cwd); }
    catch (error) { ctx.status("error", String(error?.message || error)); ctx.changed(); }
  };
  ctx.commands.register("refresh", "刷新项目摘要", refresh);
  ctx.commands.register("settings", "配置 Lumen", () => ctx.settings.open());
  ctx.search(query => {
    const needle = query.toLowerCase();
    return (current?.user_requirements || []).filter(r =>
      `${r.title} ${r.detail} ${r.status}`.toLowerCase().includes(needle)
    ).map(r => ({
      kind: "Lumen 需求", title: r.title, sub: current.cwd, run: () => ctx.settings.open(),
    }));
  });
  ctx.services.provide("lumen", {
    getState, refreshProject,
    upsertRequirement: params => project("upsertRequirement", params),
    deleteRequirement: params => project("deleteRequirement", params),
    setSummary: params => project("setSummary", params),
    listProjects: () => ctx.call("listProjects", {}),
    getSessionState: (id, cwd) => ctx.call("getSessionState", typeof id === "object" ? id : { session_id: id, cwd }),
    setSessionSummary: params => ctx.call("setSessionSummary", params),
    upsertSessionRequirement: params => ctx.call("upsertSessionRequirement", params),
    deleteSessionRequirement: params => ctx.call("deleteSessionRequirement", params),
    openSettings: () => ctx.settings.open(),
  });
  await ctx.onNative("lumen-updated", payload => {
    if (payload?.session_id || (current?.cwd && payload?.cwd !== current.cwd)) return;
    if (payload?.project_status) publish(payload);
    else void refresh();
  });
  await refresh();
  return { refresh };
}

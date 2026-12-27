const key = "astrism.trail.followMode";
const emit = (name, detail) => window.dispatchEvent(new CustomEvent("trail:" + name, { detail }));

export async function activate(ctx) {
  let follow = true;
  try {
    const saved = localStorage.getItem(key) ?? localStorage.getItem("astrism.iris.followMode");
    follow = saved !== "false" && saved !== "0";
  } catch {}
  ctx.onDispose(() => emit("stop"));
  ctx.services.provide("trail", {
    following: () => follow,
    setFollow(value) {
      follow = Boolean(value);
      try { localStorage.setItem(key, String(follow)); } catch {}
      emit("sync");
    },
  });
  // Preserve the established MCP event name for older agents.
  await ctx.onNative("iris-edit-intent", data => emit("intent", data));
  await ctx.onNative("trail-files", data => {
    if (ctx.settings.get().watchDisk !== false) emit("files", data);
  });
  emit("sync");
  ctx.status("active", "实时追踪已就绪");
}

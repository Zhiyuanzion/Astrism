export async function activate(ctx) {
  let delayMs = 500;
  let pending = null;

  try {
    const res = await ctx.call("delay", {});
    if (Number.isFinite(res?.delayMs) && res.delayMs > 0) delayMs = res.delayMs;
  } catch {
    // Keep fallback delay when native delay lookup is unavailable.
  }

  const doubleClickEnabled = () => ctx.settings.get().doubleClickReveal !== false;
  const tooltip = () =>
    doubleClickEnabled() ? "单击打开文件，双击打开所在文件夹" : "单击打开本地文件";
  const updateStatus = () =>
    ctx.status(
      "active",
      doubleClickEnabled() ? "单击打开文件 · 双击定位文件夹" : "单击直接打开文件",
    );

  const clearPending = () => {
    if (!pending) return;
    clearTimeout(pending.timer);
    pending = null;
  };

  const activatePath = (path, baseDir, reveal, onError) => {
    void ctx
      .call(reveal ? "reveal" : "open", { path, baseDir })
      .catch((err) => onError?.(path, err));
  };

  ctx.commands.register("open", "打开本地链接设置", () => ctx.settings.open());
  ctx.commands.register("settings", "配置本地链接行为", () => ctx.settings.open());

  ctx.services.provide("localLinks", {
    doubleClickReveal: doubleClickEnabled,
    tooltip,
    getDelayMs: () => delayMs,
    open: (path, baseDir = null) => ctx.call("open", { path, baseDir }),
    reveal: (path, baseDir = null) => ctx.call("reveal", { path, baseDir }),
    handleClick(event, button, { baseDir = null, onError = null } = {}) {
      const path = button?.dataset?.localPath || "";
      if (!path) return;
      if (!doubleClickEnabled() || event?.detail === 0) {
        clearPending();
        activatePath(path, baseDir, false, onError);
        return;
      }
      if (pending) {
        const previous = pending;
        clearTimeout(previous.timer);
        pending = null;
        if (previous.button === button && (event?.detail ?? 0) >= 2) {
          activatePath(path, baseDir, true, onError);
          return;
        }
        activatePath(previous.path, previous.baseDir, false, previous.onError);
      }
      const timer = setTimeout(() => {
        pending = null;
        activatePath(path, baseDir, false, onError);
      }, delayMs + 20);
      pending = { timer, button, path, baseDir, onError };
    },
  });

  ctx.settings.onChange(() => {
    updateStatus();
    ctx.changed();
  });

  ctx.onDispose(() => {
    clearPending();
  });

  updateStatus();
}

import { api, isTauriEnv } from "../api.js";
import { store, notifyStore } from "../store.js";
import { generatedAgentPlugin } from "../../plugins/registry.js";
import { getService, provideService } from "./services.js";
import { API_VERSION, glyph, parsePackage, validateManifest, targets } from "./packages.js";

const LOCAL = "hub.plugins.packages.v1",
  FIRST_INSTALL = "hub.plugins.firstInstall.",
  prefix = (id) => "hub.plugin." + id + ".";
const loadJSON = (key, fallback) => {
  try {
    return JSON.parse(localStorage.getItem(key) ?? "null") ?? fallback;
  } catch {
    return fallback;
  }
};
function scopedStorage(id) {
  const path = (k) => {
    if (typeof k !== "string" || !k || k.length > 150) throw Error("存储键无效");
    return prefix(id) + "data." + k;
  };
  return {
    get: (k, initial = null) => loadJSON(path(k), initial),
    set: (k, v) => localStorage.setItem(path(k), JSON.stringify(v)),
    remove: (k) => localStorage.removeItem(path(k)),
  };
}
const message = (e) => String(e?.message || e || "未知错误").slice(0, 400);
// Package versions are independent of the connected CLI's own version.
function newerVersion(candidate, current) {
  if (!candidate || !current) return false;
  const [a, ap] = String(candidate).split(/-(.*)/s);
  const [b, bp] = String(current).split(/-(.*)/s);
  const av = a.split(".").map(Number), bv = b.split(".").map(Number);
  for (let i = 0; i < Math.max(av.length, bv.length); i++) {
    const diff = (av[i] || 0) - (bv[i] || 0);
    if (diff) return diff > 0;
  }
  if (!ap || !bp) return !ap && !!bp;
  const partsA = ap.split("."), partsB = bp.split(".");
  for (let i = 0; i < Math.max(partsA.length, partsB.length); i++) {
    const x=partsA[i], y=partsB[i];
    if (x === y) continue;
    if (x === undefined || y === undefined) return y === undefined;
    const xn=/^\d+$/.test(x), yn=/^\d+$/.test(y);
    if(xn && yn) return Number(x)>Number(y);
    if(xn!==yn) return yn;
    return x>y;
  }
  return false;
}
const safeCall = (fn) => {
  try {
    Promise.resolve(fn()).catch(console.warn);
  } catch (e) {
    console.warn(e);
  }
};

export function createPluginHost({ views, switchView, newChat, galaxia, stella, swarmRooms, focusWindow }) {
  const entries = new Map(),
    subscribers = new Set(),
    bus = new EventTarget();
  let visible = false;
  let loading = true;
  let serviceNotificationPending = false;
  const changed = (item, services = false) => {
    for (const fn of subscribers) safeCall(() => fn(item));
    if (services && !serviceNotificationPending) {
      serviceNotificationPending = true;
      const flush = () => { serviceNotificationPending = false; notifyStore("plugins"); };
      if (document.hidden) queueMicrotask(flush);
      else requestAnimationFrame(flush);
    }
  };
  window.addEventListener("astrism:show-plugin", ({ detail }) => switchView("plugins", detail));
  const lookup = (id) => {
    const item = entries.get(id);
    if (!item) throw Error("插件不存在");
    return item;
  };
  const open = (id) => {
    const item = lookup(id);
    if (item.phase === "active" && views[id]) switchView(id);
    else switchView("plugins", id);
  };
  function log(item, error) {
    item.error = message(error);
    item.log.unshift({ time: Date.now(), text: item.error });
    item.log.length = Math.min(item.log.length, 12);
    changed(item);
  }
  const catalog = new Map();
  const bundledCatalog = new Map();
  let remoteOfferIds = new Set();
  let catalogRefresh;
  function refreshCatalog() {
    if (!isTauriEnv() || loading) return Promise.resolve();
    if (catalogRefresh) return catalogRefresh;
    catalogRefresh = (async () => {
      const rows = await api.pluginPackageCatalog(true);
      const incoming = new Map();
      for (const row of rows) {
        try {
          if (new URL(row.packageUrl).protocol !== "https:" || row.format !== "directory") continue;
          if (bundledCatalog.get(row.id)?.builtIn) continue;
          const offer = { ...row, firstInstall: false };
          validateManifest({ apiVersion: API_VERSION, permissions: [], commands: [], ...offer });
          incoming.set(offer.id, offer);
        } catch (e) {
          console.warn("Invalid marketplace offer", row?.id, e);
        }
      }
      // A refresh only changes offers, never installed code or enablement.
      for (const id of new Set([...remoteOfferIds, ...incoming.keys()])) {
        const current = entries.get(id);
        if (current?.busy) { if (remoteOfferIds.has(id)) incoming.set(id, catalog.get(id)); continue; }
        const bundled = bundledCatalog.get(id);
        const next = incoming.get(id) ?? bundled;
        if (current?.installed) {
          if (current.def.installedPackage) {
            if (next) { catalog.set(id, next); current.downloadable = true; }
            else { catalog.delete(id); current.downloadable = false; }
          }
          continue;
        }
        if (current) entries.delete(id);
        if (next) {
          catalog.set(id, next);
          try { registerOffer(next); } catch (e) { console.warn("Invalid marketplace offer", id, e); }
        } else catalog.delete(id);
      }
      remoteOfferIds = new Set(incoming.keys());
      changed(null);
    })().finally(() => { catalogRefresh = null; });
    return catalogRefresh;
  }
  function register(def, native = {}) {
    const manifest = validateManifest(def.manifest),
      { id } = manifest;
    if (entries.has(id) || Object.hasOwn(views, id)) throw Error("插件 ID 已存在 " + id);
    const trusted = manifest.permissions.includes("native");
    const saved = trusted ? native : loadJSON(prefix(id) + "settings", {});
    const record = def.installedPackage;
    const defaults = Object.fromEntries(
      (manifest.fields || []).filter((f) => f.type !== "password").map((f) => [f.key, f.default]),
    );
    const item = {
      id,
      manifest,
      def,
      native: trusted,
      get connection() { return def.agent ?? (trusted ? store.config.agent_connections?.[id] : null); },
      get registryId() { return this.connection?.adapter?.registry?.id ?? (trusted ? store.config.agent_registry_ids?.[id] : null); },
      installed: !def.offer,
      builtIn: bundledCatalog.get(id)?.builtIn === true,
      downloadable: catalog.has(id) && !bundledCatalog.get(id)?.builtIn,
      packageVersion: record?.version || "",
      get marketVersion() { return this.builtIn ? "" : catalog.get(id)?.version || ""; },
      get cliInstall() { return catalog.get(id)?.cliInstall ?? manifest.cliInstall; },
      get updateAvailable() { return this.installed && this.downloadable && newerVersion(this.marketVersion, this.packageVersion || manifest.version); },
      enabled:
        !def.offer && (record ? record.enabled : typeof saved?.enabled === "boolean" ? saved.enabled : !manifest.defaultDisabled),
      settings: { ...defaults, ...saved?.settings },
      phase: "disabled",
      error: "",
      log: [],
      status: null,
      instance: null,
      busy: false,
      commands: new Map(),
      lastRefresh: 0,
    };
    entries.set(id, item);
    return item;
  }
  function persistLocal(defs = [...entries.values()].map((x) => x.def)) {
    localStorage.setItem(LOCAL, JSON.stringify(defs.filter((d) => d.local && !d.installedPackage).map((d) => d.source)));
  }
  function installedDefinition(record) {
    return { ...parsePackage(record.source, { baseUrl: record.baseUrl }), installedPackage: record };
  }
  async function install(def, record = null) {
    if (loading) throw Error("正在读取插件列表，请稍候");
    const safe = record ? installedDefinition(record) : parsePackage(def.source);
    const id = safe.manifest.id;
    const previous = entries.get(id);
    if (previous && !previous.def.offer && (!previous.def.local || (previous.busy && !record))) throw Error("插件 ID 已被占用：" + id);
    if (!previous && Object.hasOwn(views, id)) throw Error("插件 ID 已被占用：" + id);
    if (safe.runtime && !isTauriEnv()) throw Error("代码插件需要 Astrism 桌面应用");
    const installed = record ? safe : isTauriEnv() ? installedDefinition(await api.pluginPackageInstall(safe.source)) : safe;
    if (installed.installedPackage) markFirstInstall(id);
    const native = installed.hasBackend ? await nativeSettings(id).catch(e => {
      console.warn("无法读取插件设置", id, e);
      return {};
    }) : undefined;
    if (previous) {
      dispose(previous, true);
      entries.delete(id);
    }
    const item = register(installed, native);
    if (!installed.installedPackage) {
      try { persistLocal(); }
      catch (e) { entries.delete(id); if (previous) { entries.set(id, previous); await activate(previous); } throw e; }
    }
    changed(item);
    if (item.enabled) await activate(item);
    if (item.def.agentSpec) notifyStore("agent-catalog");
    return item;
  }
  function registerAdapter(agent) {
    const item = register(generatedAgentPlugin(agent));
    item.enabled = !store.config.agent_disabled?.includes(agent.id);
    return item;
  }
  async function generateAdapter(manifest) {
    const agent = await api.generateAgentAdapter(manifest);
    return activateAdapter(agent);
  }
  async function installRegistryAgent(id, version) {
    const { agent, methods, pluginId } = await api.acpRegistryInstall(id, version);
    if (pluginId) {
      const item = entries.get(pluginId)?.installed ? lookup(pluginId) : await installManaged(pluginId);
      (store.config.agent_connections ??= {})[pluginId] = agent;
      changed(item, true);
      notifyStore("agent-catalog");
      return { item, methods };
    }
    const previous = entries.get("agent-" + agent.id);
    if (previous) {
      dispose(previous, true);
      entries.delete(previous.id);
    }
    return { item: await activateAdapter(agent), methods };
  }
  async function activateAdapter(agent) {
    const item = registerAdapter(agent);
    const agents = store.config.custom_agents ??= [];
    const pos = agents.findIndex(a => a.id === agent.id);
    if (pos < 0) agents.push(agent);
    else agents[pos] = agent;
    await activate(item);
    notifyStore("agent-catalog");
    return item;
  }
  async function removeAdapter(item) {
    if (!item.connection || item.busy) throw Error("当前连接不可移除");
    await api.removeCustomAgent(item.connection.id);
    if (item.native) {
      delete store.config.agent_connections[item.id];
      changed(item, true);
      notifyStore("agent-catalog");
      return;
    }
    dispose(item);
    entries.delete(item.id);
    store.config.custom_agents = store.config.custom_agents.filter(a => a.id !== item.def.agent.id);
    changed(item, true);
    notifyStore("agent-catalog");
  }
  async function nativeSettings(id) {
    return (await api.pluginList()).find(plugin => plugin.id === id);
  }
  function registerOffer(offer) {
    return register({ manifest: { apiVersion: API_VERSION, permissions: [], commands: [], ...offer }, offer });
  }
  function markFirstInstall(id) {
    if (!bundledCatalog.get(id)?.firstInstall) return;
    try { localStorage.setItem(FIRST_INSTALL + id, "1"); }
    catch (e) { console.warn("无法保存插件初次安装状态", id, e); }
  }
  async function installBundle(input, def = null) {
    if (loading) throw Error("Plugins are still loading");
    const checked = def ?? parsePackage(await api.pluginPackageBundleManifest(input));
    const id = checked.manifest.id;
    const prior = entries.get(id);
    if (prior && !prior.def.offer && (!prior.def.local || prior.busy)) throw Error("Plugin ID already in use");
    if (!prior && Object.hasOwn(views, id)) throw Error("Plugin ID already in use");
    const record = await api.pluginPackageInstallBundle({ ...input, expectedId: id });
    return install(checked, record);
  }
  async function installManaged(id, update = false) {
    const item = lookup(id);
    if (item.busy || (item.installed && !update)) return item;
    item.busy = true;
    changed(item);
    try {
      const offer = catalog.get(id);
      if (offer.format === "zip") {
        const record = await api.pluginPackageInstallBundle({ url: offer.packageUrl, expectedId: id });
        return await install(installedDefinition(record), record);
      }
      const def = parsePackage(await api.pluginPackageFetch(offer.packageUrl));
      if (def.manifest.id !== id) throw Error("下载的包与插件目录不匹配");
      const record = await api.pluginPackageInstall(def.source);
      return await install(def, record);
    } finally {
      item.busy = false;
      changed(entries.get(id) ?? null, true);
      notifyStore("agent-catalog");
    }
  }
  async function uninstallManaged(id) {
    await uninstall(id);
    notifyStore("agent-catalog");
  }
  async function uninstall(id) {
    const item = lookup(id);
    if (!item.def.local || item.busy) throw Error("当前插件不可卸载");
    if (item.def.installedPackage) {
      // Remember the explicit uninstall across app restarts.
      markFirstInstall(id);
      await api.pluginPackageRemove(id);
    }
    else persistLocal([...entries.values()].filter((x) => x !== item).map((x) => x.def));
    dispose(item);
    entries.delete(id);
    if (catalog.has(id)) registerOffer(catalog.get(id));
    for (const key of Object.keys(localStorage)) if (key.startsWith(prefix(id))) localStorage.removeItem(key);
    changed(item, true);
    if (item.def.agentSpec) notifyStore("agent-catalog");
  }
  function insertOrdered(container, node, id) {
    const keys = [...entries.keys()];
    const index = keys.indexOf(id);
    const after = [...container.children].find(
      (el) => keys.indexOf(el.dataset.plugin ?? el.dataset.view) > index,
    );
    container.insertBefore(node, after ?? null);
  }
  function mount(item, instance) {
    const { manifest: m, id, def } = item;
    const root = document.createElement("section");
    root.className = "view-panel is-hidden";
    root.id = "view-" + id;
    root.dataset.plugin = id;
    root.setAttribute("aria-label", m.name);
    instance.root = root;
    if (def.style) {
      const style = document.createElement("link");
      style.rel = "stylesheet";
      style.href = def.style;
      style.dataset.plugin = id;
      document.head.append(style);
      instance.dispose.push(() => style.remove());
    }
    if (!m.permissions.includes("view")) return;
    const btn = document.createElement("button");
    btn.className = "rail-btn";
    btn.dataset.view = id;
    btn.title = m.name + " · " + m.category;
    btn.setAttribute("aria-label", m.name);
    btn.innerHTML = glyph(m.icon);
    if (m.logo) {
      const image = document.createElement("img");
      image.className = "rail-plugin-logo";
      image.alt = "";
      image.addEventListener("error", () => { btn.innerHTML = glyph(m.icon); }, { once: true });
      image.src = m.logo;
      btn.replaceChildren(image);
    }
    instance.nav = btn;
    views.settings.before(root);
    views[id] = root;
    instance.dispose.push(() => {
      btn.remove();
      root.remove();
      delete views[id];
    });
  }
  function context(item, instance) {
    const { manifest: m, id } = item;
    const { signal } = instance.controller;
    const live = () => item.instance === instance && !signal.aborted;
    const check = (permission) => {
      if (!live()) throw new DOMException("插件已停止", "AbortError");
      if (permission && !m.permissions.includes(permission))
        throw Error(m.name + " 未声明权限 " + permission);
    };
    function cleanup(fn) {
      if (!live()) safeCall(fn);
      else instance.dispose.push(fn);
      return fn;
    }
    const storage = scopedStorage(id);
    const ctx = {
      apiVersion: API_VERSION,
      manifest: m,
      root: instance.root,
      signal,
      onDispose: cleanup,
      get visible() {
        return visible && store.activeView === id;
      },
      open: () => {
        check("view");
        open(id);
      },
      changed: () => {
        if (!live()) return;
        changed(item);
        for (const service of m.services || []) notifyStore("plugin:" + service);
      },
      refresh: () => (live() ? refresh(item) : Promise.resolve()),
      listen(target, type, fn, options = {}) {
        check();
        target.addEventListener(type, fn, { ...options, signal });
        return () => target.removeEventListener(type, fn, options);
      },
      interval(fn, ms) {
        check("poll");
        const handle = setInterval(() => {
          if (live() && visible) safeCall(fn);
        }, ms);
        return cleanup(() => clearInterval(handle));
      },
      settings: {
        get() {
          check("settings");
          return structuredClone(item.settings);
        },
        update: (patch) => {
          check("settings");
          return configure(id, { settings: patch });
        },
        onChange(fn) {
          check("settings");
          instance.onSettings.add(fn);
          return () => instance.onSettings.delete(fn);
        },
        open() {
          check("settings");
          window.dispatchEvent(new CustomEvent("astrism:open-settings-plugin", { detail: { id } }));
        },
      },
      storage: Object.fromEntries(
        Object.keys(storage).map((k) => [
          k,
          (...args) => {
            check("storage");
            return storage[k](...args);
          },
        ]),
      ),
      async call(command, params = {}) {
        check("native");
        if (!m.commands.includes(command)) throw Error("未声明的本机命令 " + command);
        const revision = instance.revision;
        const result = await api.pluginInvoke(id, command, params);
        check();
        if (instance.revision !== revision) throw new DOMException("插件设置已更新", "AbortError");
        return result;
      },
      async onNative(name, fn) {
        check("events");
        check("native");
        if (!(m.events || []).includes(name)) throw Error("未声明的本机事件 " + name);
        const stop = await api.listen(name, (event) => {
          if (live()) safeCall(() => fn(event.payload));
        });
        return cleanup(stop);
      },
      events: {
        on(name, fn) {
          check("events");
          return ctx.listen(bus, name, (e) => safeCall(() => fn(structuredClone(e.detail))));
        },
        emit(name, data) {
          check("events");
          bus.dispatchEvent(new CustomEvent(id + ":" + name, { detail: structuredClone(data) }));
        },
      },
      services: {
        provide(name, value) {
          check("services");
          if (!m.services?.includes(name)) throw Error("未声明的服务 " + name);
          return cleanup(provideService(item, name, value));
        },
        get(name) {
          check("services");
          return getService(name);
        },
      },
      commands: {
        execute(key) {
          check("commands");
          return execute(id, key);
        },
        register(name, title, run) {
          check("commands");
          if (item.commands.has(name) || typeof run !== "function" || !/^[a-zA-Z][\w-]*$/.test(name))
            throw Error("重复或无效命令 " + name);
          item.commands.set(name, { title, run });
          return () => item.commands.delete(name);
        },
      },
      search(fn) {
        check("search");
        instance.search = fn;
      },
      status(level, text) {
        if (!live()) return;
        item.status = { level, text: String(text).slice(0, 200) };
        changed(item);
      },
      metric(label, value, tone = "") {
        check("metrics");
        if (!instance.metric) {
          const chip = document.createElement("button");
          chip.type = "button";
          chip.dataset.plugin = id;
          chip.onclick = ctx.open;
          chip.append(document.createElement("span"), document.createElement("strong"));
          insertOrdered(document.querySelector("#plugin-metrics"), chip, id);
          instance.metric = chip;
          cleanup(() => chip.remove());
        }
        const chip = instance.metric;
        chip.className = "metric-chip" + (["warn", "danger"].includes(tone) ? " is-" + tone : "");
        chip.firstChild.textContent = label;
        chip.lastChild.textContent = value;
        chip.title = "打开 " + m.name;
      },
      workspace: {
        open(target, arg) {
          check("workspace");
          if (target === "newChat") return newChat(arg);
          if (target === "galaxia") return galaxia();
          if (target === "stella") return stella?.();
          if (target === "swarmRooms") return swarmRooms?.();
          if (!Object.hasOwn(targets, target)) throw Error("未知工作区页面");
          switchView(target === "workspace" ? "herdr" : target);
        },
        focus() {
          check("workspace");
          return focusWindow();
        },
      },
      async copy(text) {
        check("copy");
        await api.copyText(text);
      },
    };
    return Object.freeze(ctx);
  }

  function schedule(item) {
    const instance = item.instance;
    if (!instance) return;
    clearTimeout(instance.timer);
    if (!visible || item.phase !== "active" || !instance.control?.refresh || !instance.control.poll) return;
    let ms;
    try {
      ms = typeof instance.control.poll === "function" ? instance.control.poll() : instance.control.poll;
    } catch (error) {
      log(item, error);
      return;
    }
    if (!Number.isFinite(ms) || ms <= 0) return;
    instance.timer = setTimeout(() => refresh(item), ms);
  }
  function refresh(item) {
    const active = item.instance;
    if (!active || item.phase !== "active" || !active.control?.refresh) return Promise.resolve();
    if (active.running) return active.running;
    clearTimeout(active.timer);
    active.running = Promise.resolve()
      .then(() => {
        if (active === item.instance) return active.control.refresh();
      })
      .then(() => {
        if (active === item.instance) {
          item.lastRefresh = Date.now();
          item.error = "";
          changed(item);
        }
      })
      .catch((e) => {
        if (active === item.instance && e.name !== "AbortError") log(item, e);
      })
      .finally(() => {
        active.running = null;
        if (active === item.instance) schedule(item);
      });
    return active.running;
  }
  function dispose(item, replacing = false) {
    const instance = item.instance;
    if (!instance) return;
    if (!replacing && store.activeView === item.id) switchView("plugins", item.id);
    item.instance = null;
    instance.controller.abort();
    clearTimeout(instance.timer);
    for (const fn of instance.dispose.reverse()) safeCall(fn);
    item.commands.clear();
    item.status = null;
    item.phase = "disabled";
    item.error = "";
    changed(item, true);
  }
  // The shell starts independently of optional packages. Only cancel an
  // activation if that generation is actually stopped or replaced.
  async function untilStopped(work, signal) {
    signal.throwIfAborted();
    let cancel;
    try {
      return await Promise.race([work, new Promise((_, reject) => {
        cancel = () => reject(signal.reason);
        signal.addEventListener("abort", cancel, { once: true });
      })]);
    } finally {
      signal.removeEventListener("abort", cancel);
    }
  }
  async function activate(item) {
    if (!item.installed || item.incompatible || item.instance || !item.enabled) return;
    const instance = { controller: new AbortController(), revision: 0, onSettings: new Set(), dispose: [] };
    item.instance = instance;
    item.phase = "starting";
    item.error = "";
    changed(item);
    try {
      const mod = await untilStopped(item.def.load(), instance.controller.signal);
      if (item.instance !== instance) return;
      const modules = await item.def.loadModules?.() || [];
      if (item.instance !== instance) return;
      for (const [name, value] of modules)
        instance.dispose.push(provideService(item, "module:" + item.id + "/" + name, value));
      if (item.def.installedPackage) instance.dispose.push(provideService(item, "assets:" + item.id, item.def.installedPackage.baseUrl));
      if (mod.discovery) item.def.catalog = { ...item.def.catalog, discovery: mod.discovery };
      mount(item, instance);
      const ctx = context(item, instance);
      const setup = Promise.resolve(mod.activate(ctx)).then((control) => {
        if (typeof control?.dispose === "function") ctx.onDispose(() => control.dispose());
        return control;
      });
      const control = (await untilStopped(setup, instance.controller.signal)) || {};
      if (item.instance !== instance) return;
      if (control.poll && !item.manifest.permissions.includes("poll")) throw Error("插件未声明后台刷新权限");
      instance.control = control;
      if (instance.nav) insertOrdered(document.getElementById("plugin-nav"), instance.nav, item.id);
      item.phase = "active";
      if (store.activeView === item.id) switchView(item.id);
      changed(item, true);
      if (visible) void refresh(item);
    } catch (e) {
      if (item.instance !== instance) return;
      dispose(item);
      item.phase = "failed";
      log(item, e);
    }
  }
  async function configure(id, { enabled, settings }) {
    const item = lookup(id);
    if (!item.installed || item.busy || item.incompatible) throw Error("插件未安装、正在变更或版本不匹配");
    item.busy = true;
    changed(item);
    try {
      if (settings) {
        const fields = item.manifest.fields || [];
        for (const [key, value] of Object.entries(settings)) {
          const field = fields.find((f) => f.key === key);
          if (!field) {
            if (!item.native) throw Error("未声明的设置 " + key);
            continue;
          }
          if (field.type === "password" && !item.native) throw Error("未声明的设置 " + key);
          if (
            field.type === "number"
              ? typeof value !== "number" ||
                !Number.isFinite(value) ||
                (field.min !== undefined && value < field.min) ||
                (field.max !== undefined && value > field.max)
              : field.type === "checkbox"
                ? typeof value !== "boolean"
                : typeof value !== "string"
          )
            throw Error("设置无效 " + field.label);
          if (field.type === "url") {
            let url;
            try {
              url = new URL(value);
            } catch {}
            if (!url || !["http:", "https:"].includes(url.protocol) || url.username || url.password)
              throw Error("请填写有效的 HTTP 或 HTTPS 地址");
          }
        }
      }
      let saved;
      if (item.def.agent) {
        const key = item.def.agent.id;
        await api.setAgentEnabled(key, enabled);
        const disabled = new Set(store.config.agent_disabled);
        if (enabled) disabled.delete(key);
        else disabled.add(key);
        store.config.agent_disabled = [...disabled];
        saved = { enabled, settings: {} };
        notifyStore("agent-catalog");
      } else if (item.native) saved = await api.pluginConfigure(id, { enabled, settings });
      else {
        saved = { enabled: enabled ?? item.enabled, settings: { ...item.settings, ...settings } };
        if (item.def.installedPackage && saved.enabled !== item.enabled) {
          await api.pluginPackageSetEnabled(id, saved.enabled);
          item.def.installedPackage.enabled = saved.enabled;
        }
        localStorage.setItem(prefix(id) + "settings", JSON.stringify(saved));
      }
      // Endpoint-bound lists, dialogs and pending calls must not migrate to a
      // new account. Only fields marked by the plugin trigger a fresh instance.
      const reload =
        settings &&
        item.manifest.fields?.some(
          (field) =>
            field.reloadOnChange &&
            Object.hasOwn(settings, field.key) &&
            (field.type === "password" || saved.settings[field.key] !== item.settings[field.key]),
        );
      if (reload && saved.enabled) {
        dispose(item, true);
        item.lastRefresh = 0;
      }
      item.settings = saved.settings;
      item.enabled = saved.enabled;
      if (id === "magpie") notifyStore("gateway-mode");
      if (!item.enabled) {
        dispose(item);
        item.phase = "disabled";
        item.error = "";
      } else if (!item.instance) await activate(item);
      else if (settings) {
        const inst = item.instance;
        inst.revision++;
        for (const fn of inst.onSettings) safeCall(() => fn(structuredClone(item.settings)));
        // No self-deadlock when an extension saves a preference during refresh.
        if (visible) {
          if (inst.running)
            void inst.running.then(() => {
              if (inst === item.instance) void refresh(item);
            });
          else void refresh(item);
        }
      }
      return structuredClone(item.settings);
    } catch (e) {
      log(item, e);
      throw e;
    } finally {
      item.busy = false;
      changed(item, true);
      if (item.def.agentSpec) notifyStore("agent-catalog");
    }
  }
  async function start() {
    const [available, installed, native] = isTauriEnv() ? await Promise.all([
      api.pluginPackageCatalog().catch(e => { console.warn("无法读取插件目录", e); return []; }),
      api.pluginPackageList().catch(e => { console.warn("无法读取本机插件注册表", e); return null; }),
      api.pluginList().catch(e => { console.warn("无法读取插件设置", e); return []; }),
    ]) : [[], null, []];
    for (const offer of available) { catalog.set(offer.id, offer); bundledCatalog.set(offer.id, offer); }
    for (const record of installed || []) {
      try { register(installedDefinition(record), native.find(p => p.id === record.id)); markFirstInstall(record.id); }
      catch (e) { console.warn("Failed to read installed module", record.id, e); }
    }
    for (const offer of available) {
      if (!entries.has(offer.id)) {
        try { registerOffer(offer); } catch (e) { console.warn("无法读取插件目录条目", offer.id, e); }
      }
    }
    for (const agent of store.config.custom_agents || []) {
      if (!agent.adapter) continue;
      try { registerAdapter(agent); }
      catch (e) { console.warn("Agent 插件注册失败", e); }
    }
    // The disk registry owns package installation, versions, paths and enablement.
    // Legacy declarative tools are imported once; browser preview retains its
    // existing localStorage-only implementation without pretending to load code.
    const registryAvailable = installed !== null;
    const packages = loadJSON(LOCAL, []);
    if (Array.isArray(packages)) {
      const remaining = [];
      for (const src of packages) {
        try {
          const def = parsePackage(src);
          if (entries.has(def.manifest.id)) continue;
          if (registryAvailable) {
            const record = await api.pluginPackageInstall(def.source);
            const old = loadJSON(prefix(def.manifest.id) + "settings", {});
            if (old.enabled === false) {
              await api.pluginPackageSetEnabled(record.id, false);
              record.enabled = false;
            }
            register(installedDefinition(record));
          } else {
            remaining.push(src);
            if (!def.runtime) register(def);
          }
        } catch (e) {
          remaining.push(src);
          console.warn("无法加载本地插件", e);
        }
      }
      if (registryAvailable) {
        try { localStorage.setItem(LOCAL, JSON.stringify(remaining)); }
        catch (e) { console.warn("无法保存旧插件迁移状态", e); }
      }
    }
    loading = false;
    changed(null);
    // Default modules arrive as separately distributed, real packages. Do not
    // auto-enable disabled packages or resurrect a user-uninstalled package.
    // Start each independently; a failed download stays retryable in the market.
    const defaults = registryAvailable ? [...catalog.values()].filter(offer =>
      (offer.builtIn || (offer.firstInstall && !loadJSON(FIRST_INSTALL + offer.id, false))) && !entries.get(offer.id)?.installed
    ) : [];
    await Promise.allSettled([
      ...[...entries.values()].map(async item => {
        const bundled = bundledCatalog.get(item.id);
        const record = item.def.installedPackage;
        if (record && bundled?.builtIn && bundled.builtInRevision !== JSON.parse(record.source).builtInRevision) {
          try {
            const updated = await api.pluginPackageInstall(await api.pluginPackageFetch(bundled.packageUrl));
            return await install(installedDefinition(updated), updated);
          } catch (e) { console.warn("Built-in update failed", item.id, e); }
        }
        return activate(item);
      }),
      ...defaults.map(offer => installManaged(offer.id).catch(e => {
        const item = entries.get(offer.id);
        if (item) log(item, e);
        else console.warn("插件初次安装失败", offer.id, e);
      })),
    ]);
    changed(null, true);
  }
  async function execute(id, key) {
    const item = lookup(id);
    const command = item.commands.get(key);
    if (!command || item.phase !== "active") throw Error("命令已停用");
    try {
      return await command.run();
    } catch (e) {
      log(item, e);
      throw e;
    }
  }
  function search(query) {
    const commandsOnly = query.startsWith(">");
    const q = query.replace(/^>\s*/, "").toLowerCase();
    const out = [];
    const match = (text) => text.toLowerCase().includes(q);
    if (match("插件管理 插件市场 plugins"))
      out.push({
        kind: "面板",
        title: "插件市场",
        sub: "发现、下载和管理",
        run: () => switchView("plugins"),
      });
    for (const item of entries.values()) {
      if (item.phase !== "active") continue;
      const { id, manifest: m } = item;
      if (match(m.name + " " + m.description))
        out.push({ kind: "插件", title: m.name, sub: m.description, run: () => open(id) });
      for (const [key, cmd] of item.commands) {
        if (match(m.name + " " + cmd.title))
          out.push({
            kind: m.name,
            title: cmd.title,
            sub: "插件命令",
            run: () => execute(id, key).catch(() => switchView("plugins", id)),
          });
      }
      if (!commandsOnly && item.instance.search) {
        try {
          for (const row of item.instance.search(q))
            out.push({
              ...row,
              run: () => {
                if (item.instance) (row.run || (() => open(id)))();
              },
            });
        } catch (e) {
          log(item, e);
        }
      }
    }
    return out;
  }
  return {
    start,
    refreshCatalog,
    open,
    install,
    installManaged,
    updateManaged: id => installManaged(id, true),
    installBundle,
    uninstallManaged,
    generateAdapter,
    installRegistryAgent,
    removeAdapter,
    uninstall,
    configure,
    execute,
    search,
    get loading() {
      return loading;
    },
    list: () => [...entries.values()],
    get: (id) => entries.get(id),
    subscribe(fn) {
      subscribers.add(fn);
      return () => subscribers.delete(fn);
    },
    emit(name, data) {
      bus.dispatchEvent(new CustomEvent("host:" + name, { detail: structuredClone(data) }));
    },
    setVisible(value) {
      visible = value;
      bus.dispatchEvent(new CustomEvent("host:visibility", { detail: value }));
      for (const item of entries.values()) schedule(item);
    },
    refreshAll: () => Promise.allSettled([...entries.values()].map(refresh)),
    refresh: (id) => refresh(lookup(id)),
    retry(id) {
      const item = lookup(id);
      dispose(item);
      return activate(item);
    },
    async test(id, params) {
      const item = lookup(id);
      if (!item.native || item.phase !== "active" || !item.manifest.commands.includes("test"))
        throw Error("请先启用此插件");
      return api.pluginInvoke(id, "test", params);
    },
  };
}

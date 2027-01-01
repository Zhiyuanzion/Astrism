import { subscribeStore } from "../store.js";
// Services disappear with their owner. Always resolve at the point of use.
const services = new Map();
function ready(name) {
  const entry = services.get(name);
  return entry?.owner.phase === "active" ? entry : undefined;
}
export const getService = (name) => ready(name)?.value;
export function provideService(owner, name, value) {
  if (services.has(name)) throw Error("服务已注册 " + name);
  const entry = { owner, value };
  services.set(name, entry);
  return () => {
    if (services.get(name) === entry) services.delete(name);
  };
}
export const serviceFor = (name) => ready(name)?.owner.id;
export function listServices(prefix = "") {
  const out = [];
  for (const [name, entry] of services.entries()) {
    if (entry?.owner.phase !== "active") continue;
    if (prefix && !name.startsWith(prefix)) continue;
    out.push({ name, value: entry.value, ownerId: entry.owner.id });
  }
  return out;
}

// Resolve at use time: disabling/upgrading a package removes its generation.
export const getPluginModule = (id, name) => getService("module:" + id + "/" + name);
export function watchPluginModule(id, name, mount) {
  let previous, dispose;
  function update() {
    const next = getPluginModule(id, name);
    if (previous === next) return;
    previous = next;
    dispose?.();
    dispose = next ? mount(next) : undefined;
  }
  const stop = subscribeStore(topic => { if (topic === "plugins") update(); });
  update();
  return () => { stop(); dispose?.(); };
}

export function openPlugin(id) {
  window.dispatchEvent(new CustomEvent("astrism:show-plugin", { detail: id }));
}

export function pluginAction(id, moduleName, action) {
  return (...args) => {
    const mod = getPluginModule(id, moduleName);
    return mod ? mod[action](...args) : openPlugin(id);
  };
}

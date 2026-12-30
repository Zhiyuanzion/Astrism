// Browser-only fixture; never store plaintext API keys or access a provider.
const providers = new Map();
import { invokePreview } from "../../plugins/preview.js";
const settings = async () => ({ providers: [...providers.values()], magpieEnabled: (await invokePreview("plugin_list", {})).some(p => p.id === "magpie" && p.enabled) });
const catalog = p => (p.models || "demo-model").split(/[,\n]/).map(s => s.trim()).filter(Boolean)
  .map(id => ({ id: `provider/${p.id}/${id}`, display_name: id, owned_by: p.name, reasoning_levels: [] }));
export async function gatewayPreview(action, p) {
  if (action === "settings") return settings();
  if (action === "usage") return [];
  if (action === "catalog") return {models:(await settings()).magpieEnabled ? [{ id: "magpie/demo-model", display_name: "Demo model", owned_by: "Magpie", reasoning_levels: [] }] : [...providers.values()].flatMap(catalog),errors:[]};
  if (action === "test") { if ((await settings()).magpieEnabled) throw Error("Magpie 已接管模型网关"); if (!p.url) throw Error("请填写 API 地址"); return catalog(p); }
  if (action === "save") {
    if (!p.name || !p.url) throw Error("请填写提供方名称和 API 地址");
    const old = providers.get(p.id);
    providers.set(p.id, { id:p.id, name:p.name, url:p.url, models:p.models,
      hasToken: p.token != null ? !!p.token : old?.url === p.url && !!old?.hasToken });
    return settings();
  }
  if (action === "remove") { providers.delete(p.id); return settings(); }
  throw Error("未知模型网关命令");
}

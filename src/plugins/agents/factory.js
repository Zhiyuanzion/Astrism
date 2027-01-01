// Common UI adapter for definitions supplied by installed packages.
export function agentPluginId(key) {
  return `agent-${key}`;
}

export function agentServiceName(key) {
  return `agent:${key}`;
}

export function normalizeAgentPermission(def, value) {
  const list = Array.isArray(def?.permissions) ? def.permissions : [];
  if (!list.length) return "inherit";
  const matched = list.find((item) => item.value === value);
  return matched ? matched.value : list[0].value;
}

function summarizeSettings(def, settings) {
  const parts = [];
  const mode = String(settings?.permission_mode || "").trim();
  const thinking = String(settings?.default_thinking || "").trim();
  const cliPath = String(settings?.cli_path || "").trim();
  if (mode) parts.push(`权限 ${mode}`);
  if (thinking) parts.push(`思考 ${thinking}`);
  const summary = def.settingSummary?.(settings);
  if (summary) parts.push(summary);
  if (cliPath) parts.push("自定义路径");
  if (String(settings?.acp_adapter_path || "").trim()) parts.push("Herdr · 本地 ACP");
  if (!parts.length) {
    if (def.thinkingEmbedded) return "已就绪 · 思考档位随模型";
    if (def.thinkingLevels?.length) return `已就绪 · ${(def.permissions || []).length} 种权限 / ${def.thinkingLevels.length} 档思考`;
    return `已就绪 · ${(def.permissions || []).length} 种权限`;
  }
  return parts.join(" · ");
}

export function mergeCapabilities(def, remote) {
  if (!remote || typeof remote !== "object") return def;
  const permissions = Array.isArray(remote.permissions) && remote.permissions.length
    ? remote.permissions.map((p) => {
        if (typeof p === "string") {
          const fallback = (def.permissions || []).find((item) => item.value === p);
          return fallback || { value: p, label: p, hint: "", danger: false };
        }
        const fallback = (def.permissions || []).find((item) => item.value === p.value);
        return {
          value: String(p.value),
          label: String(p.label || fallback?.label || p.value),
          hint: String(p.hint ?? fallback?.hint ?? ""),
          danger: Boolean(p.danger ?? fallback?.danger ?? false),
          ...(p.confirmMessage || fallback?.confirmMessage
            ? { confirmMessage: String(p.confirmMessage || fallback.confirmMessage) }
            : {}),
        };
      })
    : def.permissions;
  const rawLevels = remote.thinkingLevels ?? remote.thinking_levels;
  const thinkingLevels = Array.isArray(rawLevels)
    ? [...new Set(rawLevels.filter(Boolean).map(String))]
    : def.thinkingLevels || [];
  const rawAliases = remote.aliases;
  const aliases = Array.isArray(rawAliases)
    ? [...new Set([...(def.aliases || []), ...rawAliases.filter(Boolean).map(String)])]
    : def.aliases || [];
  const rawMaxImg = remote.maxImageBytes ?? remote.max_image_bytes;
  return {
    ...def,
    aliases,
    dispatchKey: remote.dispatchKey ?? remote.dispatch_key ?? def.dispatchKey ?? def.key,
    magpieId: remote.magpieId ?? remote.magpie_id ?? def.magpieId ?? def.key,
    shortName: remote.displayName ?? remote.display_name ?? def.shortName ?? def.name,
    permissions,
    thinkingLevels,
    thinkingEmbedded: Boolean(remote.thinkingEmbedded ?? remote.thinking_embedded ?? def.thinkingEmbedded),
    supportsApprovals: Boolean(remote.supportsApprovals ?? remote.supports_approvals ?? def.supportsApprovals),
    supportsStreaming: Boolean(remote.supportsStreaming ?? remote.supports_streaming ?? def.supportsStreaming),
    supportsContinue: Boolean(remote.supportsContinue ?? remote.supports_continue ?? def.supportsContinue),
    continueRequiresCwd: Boolean(remote.continueRequiresCwd ?? remote.continue_requires_cwd ?? def.continueRequiresCwd ?? true),
    supportsSteer: Boolean(remote.supportsSteer ?? remote.supports_steer ?? def.supportsSteer),
    supportsAttachments: Boolean(remote.supportsAttachments ?? remote.supports_attachments ?? def.supportsAttachments),
    maxImageBytes: typeof rawMaxImg === "number" ? rawMaxImg : (def.maxImageBytes ?? null),
    supportsNativeSystemPrompt: Boolean(remote.supportsNativeSystemPrompt ?? remote.supports_native_system_prompt ?? def.supportsNativeSystemPrompt),
    supportsCatalog: Boolean(remote.supportsCatalog ?? remote.supports_catalog ?? def.supportsCatalog),
    defaultPermission: remote.defaultPermission ?? remote.default_permission ?? def.defaultPermission ?? "",
    defaultThinking: remote.defaultThinking ?? remote.default_thinking ?? def.defaultThinking ?? "",
  };
}

export function buildAgentDescriptor(def, getSettings) {
  return {
    key: def.key,
    pluginId: def.pluginId || agentPluginId(def.key),
    fuzzyKeywords: def.fuzzyKeywords,
    gijinka: def.gijinka,
    registryId: def.registryId,
    engine: def.engine,
    name: def.name,
    shortName: def.shortName || def.name,
    aliases: [...(def.aliases || [])],
    dispatchKey: def.dispatchKey || def.key,
    galaxiaAgentType: def.galaxiaAgentType || def.key,
    magpieId: def.magpieId || def.key,
    avatar: def.avatar || "",
    theme: def.theme ? { ...def.theme } : null,
    permissions: (def.permissions || []).map((p) => ({ ...p })),
    thinkingLevels: [...(def.thinkingLevels || [])],
    thinkingEmbedded: Boolean(def.thinkingEmbedded),
    supportsApprovals: Boolean(def.supportsApprovals),
    supportsStreaming: Boolean(def.supportsStreaming),
    supportsContinue: Boolean(def.supportsContinue),
    continueRequiresCwd: def.continueRequiresCwd !== false,
    supportsSteer: Boolean(def.supportsSteer),
    supportsAttachments: Boolean(def.supportsAttachments),
    maxImageBytes: def.maxImageBytes ?? null,
    supportsNativeSystemPrompt: Boolean(def.supportsNativeSystemPrompt),
    supportsCatalog: Boolean(def.supportsCatalog),
    defaultPermission: def.defaultPermission ?? "",
    defaultThinking: def.defaultThinking ?? "",
    magpieMatchesAny: Boolean(def.magpieMatchesAny),
    magpieProviderKeywords: [...(def.magpieProviderKeywords || [])],
    magpieProviderPattern: def.magpieProviderPattern,
    picker: def.picker,
    ui: def.ui,
    getSettings,
  };
}

export function createAgentPlugin(def) {
  return {
    activate(ctx) {
      let current = def;
      const getSettings = () => ctx.settings.get();
      const build = () => buildAgentDescriptor(current, getSettings);
      const serviceKey = agentServiceName(def.key);

      let unregister = ctx.services.provide(serviceKey, build());
      const publish = () => {
        unregister();
        unregister = ctx.services.provide(serviceKey, build());
        ctx.status("active", summarizeSettings(current, getSettings()));
        ctx.changed();
      };

      // Do not invoke native "capabilities" eagerly on startup so plugin reload
      // stays side-effect free. Users or callers can query it explicitly.
      ctx.commands.register("capabilities", `查询 ${def.name} 能力清单`, async () => {
        const result = await ctx.call("capabilities");
        current = mergeCapabilities(def, result);
        publish();
        return result ?? build();
      });

      ctx.settings.onChange(() => {
        ctx.status("active", summarizeSettings(current, getSettings()));
        ctx.changed();
      });

      ctx.status("active", summarizeSettings(current, getSettings()));
    },
  };
}

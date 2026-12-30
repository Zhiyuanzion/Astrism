// Pure factory for built-in local agent plugins (no dependency on agent manifests).
// These plugins do not declare "view", so they appear in the plugin manager
// for enable/disable, settings and capability inspection without adding extra
// icons to the left navigation rail.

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
  if (settings?.fast_mode) parts.push("快速模式");
  if (cliPath) parts.push("自定义路径");
  if (String(settings?.acp_adapter_path || "").trim()) parts.push("Herdr · 本地 ACP");
  if (!parts.length) {
    if (def.thinkingEmbedded) return "已就绪 · 思考档位随模型";
    if (def.thinkingLevels?.length) return `已就绪 · ${def.permissions.length} 种权限 / ${def.thinkingLevels.length} 档思考`;
    return `已就绪 · ${def.permissions.length} 种权限`;
  }
  return parts.join(" · ");
}

export function buildAgentListing(def) {
  return {
    id: agentPluginId(def.key),
    name: def.name,
    version: "1.0.0",
    apiVersion: 1,
    author: "Astrism",
    category: "本地代理",
    icon: def.icon || "blocks",
    logo: def.avatar || "",
    accent: def.accent || "blue",
    description: def.description,
    permissions: ["settings", "commands", "services", "native"],
    commands: ["capabilities"],
    services: [agentServiceName(def.key)],
    fields: [],
  };
}

export function buildAgentManifest(def) {
  const permHints = (def.permissions || []).map((p) => p.value).join(" / ");
  const thinkPlaceholder = def.thinkingEmbedded
    ? "思考强度由模型 ID 决定，留空即可"
    : def.thinkingLevels?.length
      ? `留空跟随模型（可选：${def.thinkingLevels.join(" / ")}）`
      : "留空跟随 CLI 默认";
  return {
    ...buildAgentListing(def),
    fields: Array.isArray(def.fields) ? def.fields : [
      {
        key: "permission_mode",
        label: "默认权限模式",
        type: "text",
        default: "",
        placeholder: permHints ? `留空跟随 CLI（可选：${permHints}）` : "留空跟随 CLI",
      },
      {
        key: "default_thinking",
        label: "默认思考等级",
        type: "text",
        default: "",
        placeholder: thinkPlaceholder,
      },
      {
        key: "cli_path",
        label: "CLI 可执行文件路径",
        type: "text",
        default: "",
        placeholder: def.cliPlaceholder || `留空自动探测 ${def.key}`,
      },
      ...(Array.isArray(def.extraFields) ? def.extraFields : []),
      {
        key: "allowed_tools",
        label: "允许的工具",
        type: "text",
        default: "",
        placeholder: "逗号分隔的工具白名单，留空使用默认",
      },
      {
        key: "disallowed_tools",
        label: "禁用的工具",
        type: "text",
        default: "",
        placeholder: "逗号分隔的工具黑名单，留空不限制",
      },
      {
        key: "extra_args",
        label: "额外启动参数",
        type: "text",
        default: "",
        placeholder: "追加到 CLI 的额外参数，留空不追加",
      },
    ],
  };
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

// Used only for a pre-market configured bridge or an actual official ACP install.
// New marketplace downloads always provide their own complete fields and capabilities.
export function legacyAgentDefinition(catalog, capabilities = {}) {
  const def = mergeCapabilities({ ...catalog, permissions: [], thinkingLevels: [] }, capabilities);
  const extras = [];
  if (catalog.key === "codex") extras.push({
    key: "fast_mode", label: "快速模式 (Fast Mode)", type: "checkbox", default: false,
  });
  if (["claude", "codex", "pi"].includes(catalog.key)) extras.push({
    key: "acp_adapter_path", label: "本地 ACP 适配器", type: "select", default: "",
    options: [{ value: "", label: "自动（优先官方 ACP，未安装时回退 CLI）" }],
  });
  def.extraFields = extras;
  def.magpieMatchesAny = ["pi", "omp"].includes(catalog.key);
  def.magpieProviderKeywords = [catalog.key, catalog.magpieId, ...(catalog.fuzzyKeywords || [])];
  if (["codex", "agy"].includes(catalog.key)) def.picker = catalog.key;
  if (catalog.key === "kimi") {
    def.fields = buildAgentManifest(def).fields.filter(f =>
      !["allowed_tools", "disallowed_tools", "extra_args"].includes(f.key));
  }
  return def;
}

export function buildAgentDescriptor(def, getSettings) {
  return {
    key: def.key,
    pluginId: agentPluginId(def.key),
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

export function createAgentPreview(def) {
  return function preview(cmd, args = {}) {
    if (cmd === "capabilities") {
      return {
        ...buildAgentDescriptor(def),
        defaultPermission: args.permission_mode || def.defaultPermission || "inherit",
        defaultThinking: args.default_thinking || def.defaultThinking || "",
        settings: { ...args },
      };
    }
    throw Error("预览不支持此命令");
  };
}

import { escapeHtml } from "astrism/scripts/store.js";

function parseKeyValueLines(raw) {
  const map = {};
  for (const line of String(raw || "").split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const eq = trimmed.indexOf("=");
    if (eq <= 0) {
      throw new Error(`键值格式无效（需为 KEY=VALUE）：${trimmed}`);
    }
    const key = trimmed.slice(0, eq).trim();
    const val = trimmed.slice(eq + 1);
    if (!key || /\s/.test(key)) {
      throw new Error(`键名不能包含空白字符：${key}`);
    }
    map[key] = val;
  }
  return map;
}

function splitArgLine(raw) {
  const text = String(raw || "").trim();
  if (!text) return [];
  const out = [];
  let cur = "";
  let quote = "";
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i];
    if (quote) {
      if (ch === "\\" && quote === '"' && i + 1 < text.length) {
        cur += text[++i];
      } else if (ch === quote) {
        quote = "";
      } else {
        cur += ch;
      }
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
    } else if (/\s/.test(ch)) {
      if (cur) {
        out.push(cur);
        cur = "";
      }
    } else {
      cur += ch;
    }
  }
  if (cur) out.push(cur);
  return out;
}

export function createMagpieLibraryController(rootEl, ctx) {
  const state = {
    loading: false,
    loaded: false,
    busyKey: "",
    subtab: "skills",
    query: "",
    agentFilter: "all",
    showAddMcp: false,
    showImportPlugin: false,
    confirmRemoveKey: "",
    notice: null, // { tone: "ok" | "error", text: string }
    overview: null,
  };

  function getManagedAgents() {
    const list = state.overview?.agents;
    return Array.isArray(list) ? list : [];
  }

  function defaultSelectedAgentIds() {
    return getManagedAgents()
      .filter((a) => a.enabled !== false)
      .map((a) => a.magpie_id);
  }

  function setNotice(tone, text) {
    state.notice = text ? { tone, text } : null;
  }

  async function load(force = false) {
    if (state.loading && !force) return;
    state.loading = true;
    render();
    try {
      const overview = await ctx.call("libraryOverview");
      if (ctx.signal.aborted) return;
      state.overview = overview && typeof overview === "object" ? overview : null;
      state.loaded = true;
    } catch (err) {
      if (ctx.signal.aborted) return;
      setNotice("error", `读取资源库失败：${String(err?.message || err)}`);
    } finally {
      state.loading = false;
      if (!ctx.signal.aborted) render();
    }
  }

  async function runAction(busyKey, payload, successFallback) {
    if (state.busyKey) return;
    state.busyKey = busyKey;
    state.confirmRemoveKey = "";
    render();
    try {
      const res = await ctx.call("libraryAction", payload);
      if (ctx.signal.aborted) return;
      if (res?.overview && typeof res.overview === "object") {
        state.overview = res.overview;
        state.loaded = true;
      } else {
        await load(true);
      }
      setNotice("ok", res?.message || successFallback || "操作已完成");
      return true;
    } catch (err) {
      if (ctx.signal.aborted) return;
      setNotice("error", String(err?.message || err));
      return false;
    } finally {
      state.busyKey = "";
      if (!ctx.signal.aborted) render();
    }
  }

  function filterItems(items, textExtractor) {
    const q = state.query.trim().toLowerCase();
    const af = state.agentFilter;
    return (Array.isArray(items) ? items : []).filter((item) => {
      if (af !== "all") {
        const assigned = Array.isArray(item.agents) ? item.agents : [];
        if (af === "__unassigned__") {
          if (assigned.length > 0) return false;
        } else if (!assigned.includes(af)) {
          return false;
        }
      }
      if (!q) return true;
      return textExtractor(item).toLowerCase().includes(q);
    });
  }

  function renderAgentChips(kind, item) {
    const managed = getManagedAgents();
    const assigned = new Set(Array.isArray(item.agents) ? item.agents : []);
    const disabled = Boolean(state.busyKey);
    const chips = managed
      .map((ag) => {
        const active = assigned.has(ag.magpie_id);
        const pluginOff = ag.enabled === false;
        const title = pluginOff
          ? `${ag.label}（当前在插件面板已停用，仍可预配置分配）`
          : active
            ? `点击取消分配给 ${ag.label}`
            : `点击分配给 ${ag.label}`;
        return `<button type="button" class="mlib-agent-chip ${active ? "is-on" : ""} ${pluginOff ? "is-plugin-off" : ""}" data-mlib-toggle-agent="${escapeHtml(kind)}" data-name="${escapeHtml(item.name)}" data-agent="${escapeHtml(ag.magpie_id)}" title="${escapeHtml(title)}" aria-pressed="${active ? "true" : "false"}" ${disabled ? "disabled" : ""}>${active ? "✓ " : ""}${escapeHtml(ag.label)}</button>`;
      })
      .join("");
    const extCount = Number(item.other_agent_count || 0);
    const extBadge =
      extCount > 0
        ? `<span class="mlib-ext-badge" title="同时分配给 ${extCount} 个未接入本面板的外部工具；在本面板修改分配时会原样保留，不会被误删">+${extCount} 外部受保护</span>`
        : "";
    return `<div class="mlib-agent-row">${chips}${extBadge}</div>`;
  }

  function renderRemoveButton(kind, name) {
    const key = `${kind}:${name}`;
    const busy = Boolean(state.busyKey);
    if (state.confirmRemoveKey === key) {
      return `
        <span class="mlib-confirm-inline">
          <button type="button" class="btn btn-sm btn-danger" data-mlib-remove-confirm="${escapeHtml(kind)}" data-name="${escapeHtml(name)}" ${busy ? "disabled" : ""}>确认移除</button>
          <button type="button" class="btn btn-sm" data-mlib-remove-cancel ${busy ? "disabled" : ""}>取消</button>
        </span>
      `;
    }
    return `<button type="button" class="btn btn-sm" data-mlib-remove-ask="${escapeHtml(key)}" ${busy ? "disabled" : ""}>移除</button>`;
  }

  function renderSkillsPanel(ov) {
    const skills = filterItems(ov.skills, (s) =>
      [s.name, s.description, s.bundle, s.source].filter(Boolean).join(" "),
    );
    const busy = Boolean(state.busyKey);
    if (!skills.length) {
      return `<div class="empty-state">没有匹配的 Skill${state.query || state.agentFilter !== "all" ? "（可清空筛选条件）" : ""}</div>`;
    }
    return `
      <div class="mlib-list">
        ${skills
          .map((s) => {
            const routerMode = s.router === "direct" ? "direct" : "routed";
            const nextRouter = routerMode === "direct" ? "routed" : "direct";
            return `
              <div class="card mlib-item ${s.off_here ? "is-muted" : ""}" data-mlib-skill="${escapeHtml(s.name)}">
                <div class="mlib-item-head">
                  <div class="mlib-item-title-wrap">
                    <span class="mlib-item-name">${escapeHtml(s.name)}</span>
                    ${s.bundle ? `<span class="tag">${escapeHtml(s.bundle)}</span>` : ""}
                    ${s.source ? `<span class="tag">${escapeHtml(s.source)}</span>` : ""}
                    ${s.own ? `<span class="tag">含本地副本</span>` : ""}
                    ${s.off_here ? `<span class="tag mlib-tag-warn">本机停用</span>` : ""}
                    ${ov.skill_router ? `<span class="tag">${routerMode === "direct" ? "直连" : "路由"}</span>` : ""}
                  </div>
                  <div class="mlib-item-actions">
                    ${
                      ov.skill_router
                        ? `<button type="button" class="btn btn-sm" data-mlib-skill-router-mode="${escapeHtml(s.name)}" data-mode="${nextRouter}" ${busy ? "disabled" : ""}>${routerMode === "direct" ? "改为路由" : "改为直连"}</button>`
                        : ""
                    }
                    <button type="button" class="btn btn-sm" data-mlib-skill-here="${escapeHtml(s.name)}" data-enable="${s.off_here ? "true" : "false"}" ${busy ? "disabled" : ""}>${s.off_here ? "本机启用" : "本机停用"}</button>
                    ${
                      s.source
                        ? `<button type="button" class="btn btn-sm" data-mlib-skill-update="${escapeHtml(s.name)}" ${busy ? "disabled" : ""}>更新</button>`
                        : ""
                    }
                    ${renderRemoveButton("skill", s.name)}
                  </div>
                </div>
                ${s.description ? `<div class="mlib-item-desc">${escapeHtml(s.description)}</div>` : ""}
                ${renderAgentChips("skill", s)}
              </div>
            `;
          })
          .join("")}
      </div>
    `;
  }

  function renderAddMcpForm() {
    const managed = getManagedAgents();
    const defaults = new Set(defaultSelectedAgentIds());
    const busy = Boolean(state.busyKey);
    return `
      <form class="card mlib-form-card" id="mlib-add-mcp-form">
        <div class="mlib-form-head">
          <strong>添加 MCP 服务器（仅分配给已选的接入 Agent）</strong>
          <button type="button" class="btn btn-sm" data-mlib-close-add-mcp>收起</button>
        </div>
        <div class="mlib-form-grid">
          <label class="mlib-field">
            <span>名称</span>
            <input class="input input-mono" name="name" required placeholder="例如 context7" />
          </label>
          <label class="mlib-field">
            <span>传输方式</span>
            <select class="input" name="transport">
              <option value="stdio">stdio（本地命令）</option>
              <option value="http">http（远程 URL）</option>
            </select>
          </label>
          <label class="mlib-field mlib-field-wide">
            <span>命令或 URL</span>
            <input class="input input-mono" name="target" required placeholder="stdio 填 npx / node，http 填 https://..." />
          </label>
          <label class="mlib-field mlib-field-wide">
            <span>命令参数（仅 stdio，空格分隔，可用引号）</span>
            <input class="input input-mono" name="args" placeholder="例如 -y @upstash/context7-mcp" />
          </label>
          <label class="mlib-field">
            <span>环境变量 env（stdio，每行 KEY=VALUE）</span>
            <textarea class="input input-mono" name="env" rows="2" placeholder="API_KEY=..."></textarea>
          </label>
          <label class="mlib-field">
            <span>请求头 headers（http，每行 KEY=VALUE）</span>
            <textarea class="input input-mono" name="headers" rows="2" placeholder="Authorization=Bearer ..."></textarea>
          </label>
        </div>
        <div class="mlib-form-agents">
          <span class="mlib-pref-label">分配给接入 Agent</span>
          ${managed
            .map(
              (ag) => `
              <label class="mlib-check-pill">
                <input type="checkbox" name="agents" value="${escapeHtml(ag.magpie_id)}" ${defaults.has(ag.magpie_id) ? "checked" : ""} />
                <span>${escapeHtml(ag.label)}</span>
              </label>
            `,
            )
            .join("")}
          <label class="mlib-check-pill" title="不随 Magpie 云同步/备份带到其他设备">
            <input type="checkbox" name="local" />
            <span>仅本机 (--local)</span>
          </label>
        </div>
        <div class="mlib-form-foot">
          <button type="submit" class="btn btn-sm btn-primary" ${busy ? "disabled" : ""}>${state.busyKey === "add_mcp" ? "添加中..." : "添加并同步"}</button>
        </div>
      </form>
    `;
  }

  function renderMcpPanel(ov) {
    const items = filterItems(ov.mcp, (m) =>
      [m.name, m.transport, m.target_preview, m.bundle, ...(m.env_keys || []), ...(m.header_keys || [])]
        .filter(Boolean)
        .join(" "),
    );
    const busy = Boolean(state.busyKey);
    const formHtml = state.showAddMcp ? renderAddMcpForm() : "";
    if (!items.length) {
      return `${formHtml}<div class="empty-state">没有匹配的 MCP 服务器${state.query || state.agentFilter !== "all" ? "（可清空筛选条件）" : ""}</div>`;
    }
    return `
      ${formHtml}
      <div class="mlib-list">
        ${items
          .map((m) => {
            const routerMode = m.router_mode === "direct" ? "direct" : "shared";
            const nextRouter = routerMode === "direct" ? "shared" : "direct";
            const envTag =
              Array.isArray(m.env_keys) && m.env_keys.length
                ? `<span class="tag" title="已配置环境变量（仅展示键名，值已脱敏）">env: ${escapeHtml(m.env_keys.join(", "))}</span>`
                : "";
            const headerTag =
              Array.isArray(m.header_keys) && m.header_keys.length
                ? `<span class="tag" title="已配置请求头（仅展示键名，值已脱敏）">header: ${escapeHtml(m.header_keys.join(", "))}</span>`
                : "";
            return `
              <div class="card mlib-item ${m.paused ? "is-muted" : ""}" data-mlib-mcp="${escapeHtml(m.name)}">
                <div class="mlib-item-head">
                  <div class="mlib-item-title-wrap">
                    <span class="mlib-item-name">${escapeHtml(m.name)}</span>
                    <span class="tag">${escapeHtml(m.transport || "stdio")}</span>
                    ${m.bundle ? `<span class="tag">${escapeHtml(m.bundle)}</span>` : ""}
                    ${m.local ? `<span class="tag">仅本机</span>` : ""}
                    ${m.paused ? `<span class="tag mlib-tag-warn">已停用</span>` : ""}
                    ${ov.mcp_hub ? `<span class="tag">${routerMode === "direct" ? "直连" : "Hub 共享"}</span>` : ""}
                  </div>
                  <div class="mlib-item-actions">
                    <button type="button" class="btn btn-sm" data-mlib-mcp-toggle="${escapeHtml(m.name)}" data-enable="${m.paused ? "true" : "false"}" ${busy ? "disabled" : ""}>${m.paused ? "启用" : "停用"}</button>
                    ${
                      ov.mcp_hub
                        ? `<button type="button" class="btn btn-sm" data-mlib-mcp-router-mode="${escapeHtml(m.name)}" data-mode="${nextRouter}" ${busy ? "disabled" : ""}>${routerMode === "direct" ? "改为共享" : "改为直连"}</button>`
                        : ""
                    }
                    ${renderRemoveButton("mcp", m.name)}
                  </div>
                </div>
                ${m.target_preview ? `<div class="mlib-item-code">${escapeHtml(m.target_preview)}</div>` : ""}
                ${envTag || headerTag ? `<div class="mlib-meta-tags">${envTag}${headerTag}</div>` : ""}
                ${renderAgentChips("mcp", m)}
              </div>
            `;
          })
          .join("")}
      </div>
    `;
  }

  function renderImportPluginForm() {
    const managed = getManagedAgents();
    const defaults = new Set(defaultSelectedAgentIds());
    const busy = Boolean(state.busyKey);
    return `
      <form class="card mlib-form-card" id="mlib-import-plugin-form">
        <div class="mlib-form-head">
          <strong>导入资源库插件（仅下发给已选的接入 Agent）</strong>
          <button type="button" class="btn btn-sm" data-mlib-close-import-plugin>收起</button>
        </div>
        <div class="mlib-form-grid">
          <label class="mlib-field mlib-field-wide">
            <span>来源（本地目录 / owner/repo / Git URL）</span>
            <input class="input input-mono" name="source" required placeholder="例如 anthropics/claude-plugins-official 或 D:/path/to/plugin" />
          </label>
          <label class="mlib-field">
            <span>指定子插件名（可选，市场仓库时填）</span>
            <input class="input input-mono" name="plugin" placeholder="留空导入来源内插件" />
          </label>
        </div>
        <div class="mlib-form-agents">
          <span class="mlib-pref-label">分配给接入 Agent</span>
          ${managed
            .map(
              (ag) => `
              <label class="mlib-check-pill">
                <input type="checkbox" name="agents" value="${escapeHtml(ag.magpie_id)}" ${defaults.has(ag.magpie_id) ? "checked" : ""} />
                <span>${escapeHtml(ag.label)}</span>
              </label>
            `,
            )
            .join("")}
        </div>
        <div class="mlib-form-foot">
          <button type="submit" class="btn btn-sm btn-primary" ${busy ? "disabled" : ""}>${state.busyKey === "import_plugin" ? "导入中..." : "导入并同步"}</button>
        </div>
      </form>
    `;
  }

  function renderPluginsPanel(ov) {
    const plugins = filterItems(ov.plugins, (p) =>
      [p.name, p.description, p.source, p.version, ...(p.skill_names || []), ...(p.mcp_names || [])]
        .filter(Boolean)
        .join(" "),
    );
    const nativeList = (Array.isArray(ov.native_plugins) ? ov.native_plugins : []).filter((np) => {
      if (state.agentFilter !== "all" && state.agentFilter !== "__unassigned__" && np.magpie_id !== state.agentFilter) {
        return false;
      }
      const q = state.query.trim().toLowerCase();
      if (!q) return true;
      return [np.agent_label, np.name, np.version, np.status, ...(np.skills || []), ...(np.mcps || [])]
        .filter(Boolean)
        .join(" ")
        .toLowerCase()
        .includes(q);
    });
    const busy = Boolean(state.busyKey);
    const formHtml = state.showImportPlugin ? renderImportPluginForm() : "";

    const managedHtml = plugins.length
      ? `
        <div class="mlib-list">
          ${plugins
            .map((p) => {
              const sNames = Array.isArray(p.skill_names) ? p.skill_names : [];
              const mNames = Array.isArray(p.mcp_names) ? p.mcp_names : [];
              return `
                <div class="card mlib-item ${p.paused ? "is-muted" : ""}" data-mlib-plugin="${escapeHtml(p.name)}">
                  <div class="mlib-item-head">
                    <div class="mlib-item-title-wrap">
                      <span class="mlib-item-name">${escapeHtml(p.name)}</span>
                      ${p.version ? `<span class="tag">v${escapeHtml(p.version)}</span>` : ""}
                      ${p.source ? `<span class="tag">${escapeHtml(p.source)}</span>` : ""}
                      ${p.paused ? `<span class="tag mlib-tag-warn">已停用</span>` : ""}
                    </div>
                    <div class="mlib-item-actions">
                      <button type="button" class="btn btn-sm" data-mlib-plugin-toggle="${escapeHtml(p.name)}" data-enable="${p.paused ? "true" : "false"}" ${busy ? "disabled" : ""}>${p.paused ? "启用" : "停用"}</button>
                      <button type="button" class="btn btn-sm" data-mlib-plugin-update="${escapeHtml(p.name)}" ${busy ? "disabled" : ""}>更新</button>
                      ${renderRemoveButton("plugin", p.name)}
                    </div>
                  </div>
                  ${p.description ? `<div class="mlib-item-desc">${escapeHtml(p.description)}</div>` : ""}
                  ${
                    sNames.length || mNames.length
                      ? `
                      <div class="mlib-meta-tags">
                        ${sNames.length ? `<span class="tag">包含 ${sNames.length} 个 Skill：${escapeHtml(sNames.slice(0, 6).join(", "))}${sNames.length > 6 ? "…" : ""}</span>` : ""}
                        ${mNames.length ? `<span class="tag">包含 ${mNames.length} 个 MCP：${escapeHtml(mNames.join(", "))}</span>` : ""}
                      </div>
                    `
                      : ""
                  }
                  ${renderAgentChips("plugin", p)}
                </div>
              `;
            })
            .join("")}
        </div>
      `
      : `<div class="empty-state">暂无匹配的 Magpie 资源库插件${state.query || state.agentFilter !== "all" ? "（可清空筛选条件）" : "，可点击上方「导入插件」添加"}</div>`;

    const nativeHtml = nativeList.length
      ? `
        <details class="card mlib-native-box">
          <summary class="mlib-native-summary">
            <span>已接入 Agent 的原生插件（只读 · ${nativeList.length} 项）</span>
            <span class="tag">由各 Agent 自行加载</span>
          </summary>
          <div class="mlib-native-list">
            ${nativeList
              .map(
                (np) => `
                <div class="mlib-native-row">
                  <div class="mlib-native-head">
                    <span class="tag">${escapeHtml(np.agent_label)}</span>
                    <strong class="mlib-item-name">${escapeHtml(np.name)}</strong>
                    ${np.version ? `<span class="mlib-native-ver">${escapeHtml(np.version)}</span>` : ""}
                    ${np.status ? `<span class="mlib-native-status">${escapeHtml(np.status)}</span>` : ""}
                  </div>
                  ${
                    (np.skills?.length || np.mcps?.length || np.hooks?.length)
                      ? `<div class="mlib-meta-tags">
                          ${np.skills?.length ? `<span class="tag">Skills (${np.skills.length}): ${escapeHtml(np.skills.slice(0, 5).join(", "))}${np.skills.length > 5 ? "…" : ""}</span>` : ""}
                          ${np.mcps?.length ? `<span class="tag">MCP: ${escapeHtml(np.mcps.join(", "))}</span>` : ""}
                          ${np.hooks?.length ? `<span class="tag">Hooks: ${np.hooks.length}</span>` : ""}
                        </div>`
                      : ""
                  }
                </div>
              `,
              )
              .join("")}
          </div>
        </details>
      `
      : "";

    return `${formHtml}${managedHtml}${nativeHtml}`;
  }

  function render() {
    if (!rootEl) return;
    const ov = state.overview;
    if (!ov) {
      rootEl.innerHTML = `
        <div class="card mlib-shell">
          <div class="empty-state">${state.loading ? "正在读取 Magpie 资源库..." : "点击刷新加载 Magpie 资源库"}</div>
        </div>
      `;
      return;
    }

    const busy = Boolean(state.busyKey);
    const managed = getManagedAgents();
    const skillCount = Array.isArray(ov.skills) ? ov.skills.length : 0;
    const mcpCount = Array.isArray(ov.mcp) ? ov.mcp.length : 0;
    const pluginCount = Array.isArray(ov.plugins) ? ov.plugins.length : 0;

    const warningBanner =
      !ov.available || ov.warning
        ? `
          <div class="mlib-banner is-warn">
            <span>${escapeHtml(ov.warning || "未检测到 Magpie CLI，部分管理操作不可用。")}</span>
            <button type="button" class="btn btn-sm" data-mlib-open-settings>配置路径</button>
          </div>
        `
        : "";

    const noticeBanner = state.notice
      ? `
        <div class="mlib-banner ${state.notice.tone === "error" ? "is-error" : "is-ok"}">
          <span>${escapeHtml(state.notice.text)}</span>
          <button type="button" class="btn btn-sm" data-mlib-dismiss-notice>关闭</button>
        </div>
      `
      : "";

    let bodyHtml = "";
    if (state.subtab === "skills") bodyHtml = renderSkillsPanel(ov);
    else if (state.subtab === "mcp") bodyHtml = renderMcpPanel(ov);
    else bodyHtml = renderPluginsPanel(ov);

    const primaryAction =
      state.subtab === "skills"
        ? `<button type="button" class="btn btn-sm" data-mlib-skill-update-all ${busy || !ov.available ? "disabled" : ""}>更新全部 Skill</button>`
        : state.subtab === "mcp"
          ? `<button type="button" class="btn btn-sm btn-primary" data-mlib-toggle-add-mcp ${busy || !ov.available ? "disabled" : ""}>${state.showAddMcp ? "收起表单" : "+ 添加 MCP"}</button>`
          : `<button type="button" class="btn btn-sm btn-primary" data-mlib-toggle-import-plugin ${busy || !ov.available ? "disabled" : ""}>${state.showImportPlugin ? "收起表单" : "+ 导入插件"}</button>`;

    rootEl.innerHTML = `
      <div class="mlib-shell">
        <div class="card mlib-toolbar-card">
          <div class="mlib-toolbar-top">
            <div class="tab-group" role="tablist" aria-label="Magpie 资源库分类">
              <button type="button" class="tab-btn ${state.subtab === "skills" ? "is-active" : ""}" data-mlib-subtab="skills">Skills (${skillCount})</button>
              <button type="button" class="tab-btn ${state.subtab === "mcp" ? "is-active" : ""}" data-mlib-subtab="mcp">MCP (${mcpCount})</button>
              <button type="button" class="tab-btn ${state.subtab === "plugins" ? "is-active" : ""}" data-mlib-subtab="plugins">插件管理 (${pluginCount})</button>
            </div>
            <div class="mlib-toolbar-actions">
              <button type="button" class="mlib-router-pill ${ov.skill_router ? "is-on" : ""}" data-mlib-toggle-skill-router ${busy || !ov.available ? "disabled" : ""} title="开启后向每个 Agent 暴露统一的 magpie-skills 路由技能">Skill Router: ${ov.skill_router ? "开" : "关"}</button>
              <button type="button" class="mlib-router-pill ${ov.mcp_hub ? "is-on" : ""}" data-mlib-toggle-mcp-router ${busy || !ov.available ? "disabled" : ""} title="开启后由 Magpie MCP Hub 统一代理所有 MCP">MCP Hub: ${ov.mcp_hub ? "开" : "关"}</button>
              ${primaryAction}
              <button type="button" class="btn btn-sm" data-mlib-sync ${busy || !ov.available ? "disabled" : ""}>${state.busyKey === "sync" ? "同步中..." : "同步到 Agent"}</button>
            </div>
          </div>
          <div class="mlib-toolbar-bottom">
            <input class="input mlib-search-input" type="search" id="mlib-search-input" placeholder="筛选名称、描述、来源或包名..." value="${escapeHtml(state.query)}" />
            <div class="mlib-agent-filters">
              <span class="mlib-pref-label">仅管已接入 Agent</span>
              <button type="button" class="magpie-provider-chip ${state.agentFilter === "all" ? "is-on" : ""}" data-mlib-filter-agent="all">全部</button>
              ${managed
                .map(
                  (ag) => `<button type="button" class="magpie-provider-chip ${state.agentFilter === ag.magpie_id ? "is-on" : ""}" data-mlib-filter-agent="${escapeHtml(ag.magpie_id)}">${escapeHtml(ag.label)}</button>`,
                )
                .join("")}
              <button type="button" class="magpie-provider-chip ${state.agentFilter === "__unassigned__" ? "is-on" : ""}" data-mlib-filter-agent="__unassigned__">未分配</button>
            </div>
          </div>
        </div>
        ${warningBanner}
        ${noticeBanner}
        ${bodyHtml}
      </div>
    `;

    // Restore search cursor cleanly if user was typing.
    const searchEl = rootEl.querySelector("#mlib-search-input");
    if (searchEl && state._focusSearch) {
      state._focusSearch = false;
      searchEl.focus();
      const len = searchEl.value.length;
      searchEl.setSelectionRange(len, len);
    }
  }

  function findItem(kind, name) {
    const ov = state.overview;
    if (!ov) return null;
    const list = kind === "skill" ? ov.skills : kind === "mcp" ? ov.mcp : ov.plugins;
    return (Array.isArray(list) ? list : []).find((x) => x.name === name) || null;
  }

  function onClick(e) {
    const subBtn = e.target.closest("[data-mlib-subtab]");
    if (subBtn) {
      state.subtab = subBtn.dataset.mlibSubtab;
      state.confirmRemoveKey = "";
      render();
      return;
    }

    const filterBtn = e.target.closest("[data-mlib-filter-agent]");
    if (filterBtn) {
      state.agentFilter = filterBtn.dataset.mlibFilterAgent;
      render();
      return;
    }

    if (e.target.closest("[data-mlib-open-settings]")) {
      ctx.settings.open();
      return;
    }

    if (e.target.closest("[data-mlib-dismiss-notice]")) {
      setNotice(null, "");
      render();
      return;
    }

    if (e.target.closest("[data-mlib-sync]")) {
      runAction("sync", { action: "sync" }, "已同步 Magpie 资源库到已接入 Agent");
      return;
    }

    if (e.target.closest("[data-mlib-toggle-skill-router]")) {
      const next = !state.overview?.skill_router;
      runAction("skill_router", { action: "set_skill_router", enabled: next }, `Skill Router 已${next ? "开启" : "关闭"}`);
      return;
    }

    if (e.target.closest("[data-mlib-toggle-mcp-router]")) {
      const next = !state.overview?.mcp_hub;
      runAction("mcp_router", { action: "set_mcp_router", enabled: next }, `MCP Hub 已${next ? "开启" : "关闭"}`);
      return;
    }

    if (e.target.closest("[data-mlib-toggle-add-mcp]")) {
      state.showAddMcp = !state.showAddMcp;
      render();
      return;
    }
    if (e.target.closest("[data-mlib-close-add-mcp]")) {
      state.showAddMcp = false;
      render();
      return;
    }

    if (e.target.closest("[data-mlib-toggle-import-plugin]")) {
      state.showImportPlugin = !state.showImportPlugin;
      render();
      return;
    }
    if (e.target.closest("[data-mlib-close-import-plugin]")) {
      state.showImportPlugin = false;
      render();
      return;
    }

    const agentBtn = e.target.closest("[data-mlib-toggle-agent]");
    if (agentBtn) {
      const kind = agentBtn.dataset.mlibToggleAgent;
      const name = agentBtn.dataset.name;
      const magpieId = agentBtn.dataset.agent;
      const item = findItem(kind, name);
      if (!item) return;
      const cur = new Set(Array.isArray(item.agents) ? item.agents : []);
      if (cur.has(magpieId)) cur.delete(magpieId);
      else cur.add(magpieId);
      const nextAgents = Array.from(cur);
      const action =
        kind === "skill" ? "set_skill_agents" : kind === "mcp" ? "set_mcp_agents" : "set_plugin_agents";
      runAction(`${kind}:${name}:${magpieId}`, { action, name, agents: nextAgents }, `已更新 ${name} 的接入 Agent 分配`);
      return;
    }

    const skillRouterBtn = e.target.closest("[data-mlib-skill-router-mode]");
    if (skillRouterBtn) {
      const name = skillRouterBtn.dataset.mlibSkillRouterMode;
      const mode = skillRouterBtn.dataset.mode;
      runAction(`srm:${name}`, { action: "set_skill_router_mode", name, mode }, `已切换 ${name} 为${mode === "direct" ? "直连" : "路由"}`);
      return;
    }

    const skillHereBtn = e.target.closest("[data-mlib-skill-here]");
    if (skillHereBtn) {
      const name = skillHereBtn.dataset.mlibSkillHere;
      const enabled = skillHereBtn.dataset.enable === "true";
      runAction(`shere:${name}`, { action: "set_skill_here", name, enabled }, `${name} 已在本机${enabled ? "启用" : "停用"}`);
      return;
    }

    const skillUpdateBtn = e.target.closest("[data-mlib-skill-update]");
    if (skillUpdateBtn) {
      const name = skillUpdateBtn.dataset.mlibSkillUpdate;
      runAction(`supd:${name}`, { action: "update_skill", name }, `已更新 Skill ${name}`);
      return;
    }

    if (e.target.closest("[data-mlib-skill-update-all]")) {
      runAction("supd_all", { action: "update_skill", name: null }, "已检查并更新全部 Skill");
      return;
    }

    const mcpToggleBtn = e.target.closest("[data-mlib-mcp-toggle]");
    if (mcpToggleBtn) {
      const name = mcpToggleBtn.dataset.mlibMcpToggle;
      const enabled = mcpToggleBtn.dataset.enable === "true";
      runAction(`mtog:${name}`, { action: "set_mcp_enabled", name, enabled }, `MCP ${name} 已${enabled ? "启用" : "停用"}`);
      return;
    }

    const mcpRouterBtn = e.target.closest("[data-mlib-mcp-router-mode]");
    if (mcpRouterBtn) {
      const name = mcpRouterBtn.dataset.mlibMcpRouterMode;
      const mode = mcpRouterBtn.dataset.mode;
      runAction(`mrm:${name}`, { action: "set_mcp_router_mode", name, mode }, `MCP ${name} 已切换为${mode === "direct" ? "直连" : "Hub 共享"}`);
      return;
    }

    const pluginToggleBtn = e.target.closest("[data-mlib-plugin-toggle]");
    if (pluginToggleBtn) {
      const name = pluginToggleBtn.dataset.mlibPluginToggle;
      const enabled = pluginToggleBtn.dataset.enable === "true";
      runAction(`ptog:${name}`, { action: "set_plugin_enabled", name, enabled }, `插件 ${name} 已${enabled ? "启用" : "停用"}`);
      return;
    }

    const pluginUpdateBtn = e.target.closest("[data-mlib-plugin-update]");
    if (pluginUpdateBtn) {
      const name = pluginUpdateBtn.dataset.mlibPluginUpdate;
      runAction(`pupd:${name}`, { action: "update_plugin", name }, `已更新插件 ${name}`);
      return;
    }

    const askRemoveBtn = e.target.closest("[data-mlib-remove-ask]");
    if (askRemoveBtn) {
      state.confirmRemoveKey = askRemoveBtn.dataset.mlibRemoveAsk;
      render();
      return;
    }

    if (e.target.closest("[data-mlib-remove-cancel]")) {
      state.confirmRemoveKey = "";
      render();
      return;
    }

    const confirmRemoveBtn = e.target.closest("[data-mlib-remove-confirm]");
    if (confirmRemoveBtn) {
      const kind = confirmRemoveBtn.dataset.mlibRemoveConfirm;
      const name = confirmRemoveBtn.dataset.name;
      const action = kind === "skill" ? "remove_skill" : kind === "mcp" ? "remove_mcp" : "remove_plugin";
      runAction(`rm:${kind}:${name}`, { action, name }, `已移除 ${name}`);
    }
  }

  function onInput(e) {
    if (e.target?.id === "mlib-search-input") {
      state.query = e.target.value;
      state._focusSearch = true;
      render();
    }
  }

  async function onSubmit(e) {
    if (e.target?.id === "mlib-add-mcp-form") {
      e.preventDefault();
      const fd = new FormData(e.target);
      const name = String(fd.get("name") || "").trim();
      const transport = String(fd.get("transport") || "stdio").trim();
      const target = String(fd.get("target") || "").trim();
      const args = transport === "stdio" ? splitArgLine(fd.get("args")) : [];
      const agents = fd.getAll("agents").map(String);
      const local = fd.get("local") === "on";
      let env = {};
      let headers = {};
      try {
        if (transport === "stdio") env = parseKeyValueLines(fd.get("env"));
        else headers = parseKeyValueLines(fd.get("headers"));
      } catch (err) {
        setNotice("error", String(err?.message || err));
        render();
        return;
      }
      const ok = await runAction(
        "add_mcp",
        { action: "add_mcp", name, transport, target, args, agents, env, headers, local },
        `已添加 MCP ${name}`,
      );
      if (ok) {
        state.showAddMcp = false;
        render();
      }
      return;
    }

    if (e.target?.id === "mlib-import-plugin-form") {
      e.preventDefault();
      const fd = new FormData(e.target);
      const source = String(fd.get("source") || "").trim();
      const plugin = String(fd.get("plugin") || "").trim();
      const agents = fd.getAll("agents").map(String);
      const ok = await runAction(
        "import_plugin",
        { action: "import_plugin", source, plugin: plugin || null, agents },
        `已从 ${source} 导入插件`,
      );
      if (ok) {
        state.showImportPlugin = false;
        render();
      }
    }
  }

  ctx.listen(rootEl, "click", onClick);
  ctx.listen(rootEl, "input", onInput);
  ctx.listen(rootEl, "submit", onSubmit);

  return {
    ensureLoaded() {
      if (!state.loaded && !state.loading) return load(false);
      render();
      return Promise.resolve();
    },
    refresh() {
      return load(true);
    },
    syncNow() {
      return runAction("sync", { action: "sync" }, "已同步 Magpie 资源库到已接入 Agent");
    },
    dispose() {
      state.confirmRemoveKey = "";
    },
  };
}

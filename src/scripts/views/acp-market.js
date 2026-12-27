import { api } from "../api.js";
import { escapeHtml as esc } from "../store.js";

const errorText = error => String(error?.message || error);
const label = { binary: "本机程序", npx: "Node.js · npx", uvx: "Python · uvx" };

export async function loginAgent(prompt, dialog, agent, initial) {
  prompt(agent.name + " · 登录", '<div data-acp-auth role="status">正在获取登录方式…</div>');
  const box = dialog.querySelector("[data-acp-auth]");
  try {
    const methods = initial ?? (await api.acpRegistryAuth(agent.id)).methods;
    if (!methods?.length) {
      box.textContent = "该 Agent 没有提供 ACP 登录方式。请使用它自己的登录流程或已有凭据。";
      return;
    }
    box.innerHTML = "<p>选择 Agent 提供的登录方式。</p>";
    for (const m of methods) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "btn agent-adapter-choice";
      button.innerHTML = `<strong>${esc(m.name || m.id)}</strong><small>${esc(m.description || "")}</small>`;
      button.onclick = async () => {
        box.querySelectorAll("button").forEach(b => b.disabled = true);
        const status = box.querySelector("[role=status]");
        status.textContent = "等待 Agent 完成登录，请按它的提示操作…";
        try {
          await api.acpRegistryAuth(agent.id, m.id);
          box.textContent = "Agent 已确认登录，可以新建对话。";
        } catch (e) {
          status.textContent = errorText(e);
          box.querySelectorAll("button").forEach(b => b.disabled = false);
        }
      };
      box.append(button);
    }
    box.insertAdjacentHTML("beforeend", '<p role="status"></p>');
  } catch (e) { box.textContent = errorText(e); }
}

export function openAcpMarket({ prompt, dialog, host, show, registryId, custom }) {
  prompt("添加 Agent", `
    <div class="theme-segmented" role="group" aria-label="接入方式">
      <button type="button" class="theme-seg-btn is-active" aria-pressed="true">ACP 官方目录</button>
      <button type="button" class="theme-seg-btn" data-custom-agent aria-pressed="false">自定义插件</button>
    </div>
    <section class="acp-market">
      <div class="acp-toolbar">
        <input type="search" class="input" placeholder="搜索 Agent" aria-label="搜索 ACP 官方目录">
        <button class="btn btn-sm" type="button" data-refresh>刷新</button>
      </div>
      <small role="status"></small>
      <div class="acp-results"></div>
    </section>`);
  const panel = dialog.querySelector(".acp-market");
  const search = panel.querySelector("input");
  const refresh = panel.querySelector("[data-refresh]");
  const status = panel.querySelector("[role=status]");
  const list = panel.querySelector(".acp-results");
  const customButton = dialog.querySelector("[data-custom-agent]");
  customButton.onclick = () => custom().catch(e => { status.textContent = errorText(e); });
  search.value = registryId || "";
  let catalog, busy = false;
  const installed = () => new Map(host.list().filter(i => i.connection?.adapter?.registry)
    .map(i => [i.registryId, i]));
  const render = () => {
    if (!catalog) return;
    const local = installed();
    const query = search.value.trim().toLowerCase();
    const results = catalog.agents.filter(a =>
      [a.id, a.name, a.description].join(" ").toLowerCase().includes(query));
    status.textContent = `官方 ACP Registry · ${catalog.platform} · ${results.length} 个结果`;
    list.replaceChildren();
    for (const a of results) {
      const current = local.get(a.id);
      const owner = host.list().find(i => i.native && i.registryId === a.id);
      const version = current?.connection.adapter.registry.version;
      const row = document.createElement("article");
      row.innerHTML = `<div><strong>${esc(a.name)}</strong>
        <small>${esc(version && version !== a.version ? version + " → " : "")}${esc(a.version)} · ${esc(label[a.distribution] || "暂不支持")}</small>
        ${owner ? `<small>接入已有插件 · ${esc(owner.manifest.name)}</small>` : ""}
        <p>${esc(a.description || "")}</p>
        <small>${esc(a.reason || "")}</small></div><div class="acp-actions"></div>`;
      const actions = row.querySelector(".acp-actions");
      function action(title, fn) {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "btn btn-sm";
        btn.textContent = title;
        btn.disabled = busy;
        btn.onclick = fn;
        actions.append(btn);
        return btn;
      }
      if (current) action("管理", () => { dialog.close(); show(current.id); });
      if (version !== a.version && !a.reason) {
        const button = action(current ? "更新" : owner ? "添加连接" : "安装", async () => {
          if (busy) return;
          busy = true;
          customButton.disabled = refresh.disabled = search.disabled = true;
          list.querySelectorAll("button").forEach(b => b.disabled = true);
          button.textContent = "安装中…";
          status.textContent = `正在安装 ${a.name} 并通过 Herdr 验证 ACP 连接…`;
          try {
            const { item, methods } = await host.installRegistryAgent(a.id, a.version);
            if (!panel.isConnected || !dialog.open) return;
            show(item.id);
            if (methods?.length && !current && item.enabled) await loginAgent(prompt, dialog, item.connection, methods);
            else dialog.close();
          } catch (e) {
            render();
            status.textContent = a.name + " · " + errorText(e);
          } finally {
            busy = false;
            customButton.disabled = refresh.disabled = search.disabled = false;
            list.querySelectorAll("button").forEach(b => b.disabled = false);
          }
        });
        button.classList.add("btn-primary");
        button.title = a.source || "";
      }
      list.append(row);
    }
  };
  refresh.onclick = async () => {
    refresh.disabled = true;
    status.textContent = "正在读取官方 ACP Registry…";
    try { catalog = await api.acpRegistryList(); render(); }
    catch (e) { status.textContent = "读取官方目录失败，请刷新重试。" + errorText(e); }
    finally { refresh.disabled = false; }
  };
  search.oninput = render;
  search.focus();
  void refresh.onclick();
}

import { api } from "../api.js";
import { escapeHtml as esc } from "../store.js";
import { localFilePath } from "./file-preview.js";
import { ensureToken } from "./project-files.js";

const statuses = { path:"已在 PATH 找到", project:"已在项目找到", missing:"未找到", broken:"配置的程序未找到", configured:"已配置" };
const features = { definitionProvider:"定义", referencesProvider:"引用", hoverProvider:"悬停", documentSymbolProvider:"文件符号" };
const message = e => String(e?.message || e);
const key = "agent-native";

export async function openLspSetup(cwd, host, onSaved) {
  const root = localFilePath(cwd);
  if (!root || !host?.get(key)) throw Error("请先选择本地项目并加载 Aureole 插件。");
  const dialog = document.createElement("dialog");
  dialog.className = "run-confirm lsp-setup";
  dialog.setAttribute("aria-label", "配置语言服务器");
  dialog.innerHTML = `<header><strong>语言服务器 · LSP</strong><button class="btn btn-sm" data-close>关闭</button></header>
    <p class="lsp-root"></p><p>扫描只检查文件。验证连接会启动程序，请仅为信任的项目启用本地启动器。</p>
    <div data-rows></div>
    <details><summary>自定义服务器 · JSON</summary>
      <p>此处是全部配置。workspace 留空用于所有项目，指定目录时可使用该目录下的相对启动路径。</p>
      <textarea spellcheck="false" class="input" rows="7" aria-label="服务器配置" placeholder='[{"language":"rust","extensions":["rs"],"program":"rust-analyzer","args":[]}]'></textarea>
      <button class="btn btn-sm" data-save>保存自定义配置</button>
    </details>
    <p role="status"></p><footer><button class="btn btn-sm" data-rescan>重新扫描</button>
    <button class="btn btn-sm btn-primary" data-apply>一键配置</button></footer>`;
  document.body.append(dialog);
  dialog.onclose = () => dialog.remove();
  const q = selector => dialog.querySelector(selector);
  q(".lsp-root").textContent = root;
  const rows = q("[data-rows]"), status = q("[role=status]"), raw = q("textarea");
  let token, report, busy = false, original = "";
  const selected = () => [...rows.querySelectorAll("input:checked")].map(input => report.suggested[input.value]);
  function controls() {
    const dirty = original !== raw.value;
    raw.disabled = busy;
    q("[data-apply]").disabled = busy || dirty || !selected().length;
    q("[data-save]").disabled = busy || !dirty;
    q("[data-rescan]").disabled = busy || dirty;
    for (const el of rows.querySelectorAll("button,input")) el.disabled = busy || dirty;
  }
  async function perform(fn) {
    if (busy) return;
    busy = true;
    controls();
    try { await fn(); }
    catch (error) { status.textContent = message(error); }
    finally { busy = false; controls(); }
  }
  function renderRow(row) {
    const el = document.createElement("section");
    el.dataset.language = row.language;
    const choose = Number.isInteger(row.suggestion);
    const probe = row.source === "configured" || row.source === "path";
    el.innerHTML = `<label>${choose ? `<input type="checkbox" value="${row.suggestion}" checked>` : ""}
      <strong>${esc(row.language)}</strong> · ${esc(row.extensions.map(e=>"."+e).join(", "))}</label>
      <span>${statuses[row.source]}</span>
      ${probe ? '<button class="btn btn-sm" data-probe>验证连接</button>' : ""}
      <code>${esc(row.path)}</code>
      <small>${row.workspace ? "项目 · "+esc(row.workspace) : row.source==="path" ? "全局 · PATH" : ""}</small>
      <output></output><code data-install></code>`;
    const install = el.querySelector("[data-install]");
    if (!choose && !probe) install.textContent = row.install || "请在自定义配置中修正程序路径。";
    if (probe) el.querySelector("button").onclick = () => perform(async () => {
      const result = el.querySelector("output");
      delete result.dataset.success;
      result.textContent = "正在握手…";
      install.textContent = "";
      try {
        const info = await api.projectLspQuery(token,{operation:"initialize",extension:row.extensions[0]});
        const capabilities = info.providers.map(p=>features[p]).join("、");
        result.dataset.success = "true";
        result.textContent = ["握手通过",info.name,info.version,capabilities || "未声明导航能力"].filter(Boolean).join(" · ");
      } catch(error) {
        result.dataset.success = "false";
        result.textContent = "握手失败 · "+message(error);
        install.textContent = row.install || "请检查自定义启动器及参数。";
      }
    });
    rows.append(el);
  }
  async function scan(saved = false) {
    status.textContent = saved ? "已保存，正在重新扫描…" : "正在扫描项目和 PATH…";
    token = await ensureToken(root);
    report = await api.projectLspDiscover(token);
    rows.replaceChildren();
    for (const row of report.rows) renderRow(row);
    if (!report.rows.length) rows.textContent = "项目中没有匹配的语言，可添加自定义服务器。";
    if (report.other.length) {
      const note = document.createElement("p");
      note.textContent = "其他已发现的服务器 · " + report.other.join("、");
      rows.append(note);
    }
    original = raw.value = JSON.stringify(JSON.parse(report.raw || "[]"),null,2);
    status.textContent = [saved && "已保存", report.partial && "部分目录无法读取",
      report.suggested.length ? "只添加选中项，保留已有配置。" : "没有待添加的启动器。"].filter(Boolean).join(" · ");
  }
  function save(value) {
    return perform(async () => {
      if ((host.get(key).settings.lsp_servers || "") !== report.raw) throw Error("配置已变更，请重新打开以免覆盖其他修改。");
      const settings = await host.configure(key,{settings:{lsp_servers:value}});
      onSaved?.(settings.lsp_servers || "");
      await scan(true);
    });
  }
  q("[data-close]").onclick = () => dialog.close();
  q("[data-rescan]").onclick = () => perform(() => scan());
  q("[data-apply]").onclick = () => save(JSON.stringify([...JSON.parse(report.raw || "[]"),...selected()]));
  q("[data-save]").onclick = () => save(raw.value);
  raw.oninput = rows.onchange = controls;
  dialog.showModal();
  await perform(() => scan());
}

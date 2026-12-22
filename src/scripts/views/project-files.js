import { api } from "../api.js";

// The sidebar/history is a hint, never an authorization. Backend tokens come
// only from the native project picker. Never put them in localStorage or chats.
const granted = new Map();
let viewer = null;

function localPath(value) {
  if (typeof value !== "string") return "";
  const path = value.replaceAll("/", "\\").replace(/\\+$/, "");
  if (!/^[a-z]:\\[^\\]/i.test(path) || /[\x00-\x1f\u202a-\u202e\u2066-\u2069]/.test(path)) return "";
  return path.slice(3).split("\\").every(s => s && !/[. ]$|[:*?"<>|]/.test(s)) ? path : "";
}

function node(tag, value, className) {
  const el = document.createElement(tag);
  if (value != null) el.textContent = value;
  if (className) el.className = className;
  return el;
}

function sizeOf(n) {
  if (n < 1024) return n + " B";
  if (n < 1024 ** 2) return (n / 1024).toFixed(1) + " KB";
  return (n / 1024 ** 2).toFixed(1) + " MB";
}

function hint(parent, text) {
  parent.replaceChildren(node("p", text, "pf-hint"));
}

function renderPreview(area, file) {
  if (file.kind === "text" && typeof file.text === "string") {
    if (!file.text) return hint(area, "空文件");
    const pre = node("pre", file.text);
    pre.tabIndex = 0;
    area.replaceChildren(pre);
  } else if (file.kind === "image" && /^image\/(png|jpeg|webp)$/.test(file.mime)) {
    const img = node("img");
    img.alt = "项目图片";
    img.addEventListener("error", () => {
      if (area.contains(img)) hint(area, "无法解码此图片");
    });
    img.src = "data:" + file.mime + ";base64," + file.data;
    area.replaceChildren(img);
  } else {
    hint(area, file.reason || "该文件仅显示基本信息");
  }
}

export async function openProjectFiles(cwd, relativePath = "") {
  const root = localPath(cwd);
  if (!root || viewer?.open) return;
  const key = root.toLowerCase();
  const dialog = viewer = node("dialog", null, "project-files");
  dialog.setAttribute("aria-label", "项目文件");
  // Deliberately static markup: paths, file content and errors use textContent.
  dialog.innerHTML =
    '<header><strong>项目文件</strong><small>只读</small><code dir="ltr"></code>' +
    '<button type="button" class="btn btn-sm" data-revoke hidden>停止访问</button>' +
    '<button type="button" class="btn btn-sm" data-close aria-label="关闭项目文件" title="关闭 (Esc)">×</button></header>' +
    '<div class="pf-notice" role="status"><p></p><button type="button" class="btn btn-primary btn-sm" hidden>确认项目目录</button></div>' +
    '<div class="pf-main" hidden><aside><div class="pf-nav">' +
    '<button type="button" class="btn btn-sm" data-up aria-label="上一级" title="上一级">↑</button>' +
    '<button type="button" class="btn btn-sm" data-home title="回到项目根目录">根目录</button>' +
    '<button type="button" class="btn btn-sm" data-reload>刷新</button></div>' +
    '<code class="pf-location" dir="ltr"></code><input type="search" placeholder="筛选当前目录" aria-label="筛选当前目录">' +
    '<div class="pf-list"></div><small class="pf-count" role="status"></small></aside>' +
    '<section><div class="pf-file"><code dir="ltr"></code><small></small><button type="button" class="btn btn-sm" disabled>复制路径</button></div>' +
    '<div class="pf-preview"></div></section></div>';
  const $ = selector => dialog.querySelector(selector);
  const notice = $(".pf-notice");
  const retry = $(".pf-notice button");
  const main = $(".pf-main");
  const revoke = $("[data-revoke]");
  const list = $(".pf-list");
  const input = $("input");
  const preview = $(".pf-preview");
  const copy = $(".pf-file button");
  const info = $(".pf-file small");
  const location = $(".pf-location");
  const up = $("[data-up]");
  const home = $("[data-home]");
  let token = granted.get(key);
  let folder = "", current = "", entries = [], truncated = false;
  let browsing = 0, reading = 0;
  const target = typeof relativePath === "string" ? relativePath.replaceAll("\\", "/") : "";
  const initial = target.split("/").slice(0, -1).join("/");
  $("header code").title = $("header code").textContent = root;

  function status(message, canRetry) {
    main.hidden = revoke.hidden = true;
    notice.hidden = false;
    $(".pf-notice p").textContent = message;
    retry.hidden = !canRetry;
  }

  function failed(err, area) {
    const message = String(err?.message || err);
    if (message.includes("项目授权已失效")) {
      granted.delete(key);
      token = null;
      status("项目授权已失效，请重新确认目录。", true);
    } else {
      hint(area, message);
    }
  }

  function draw() {
    const term = input.value.trim().toLowerCase();
    const shown = entries.filter(entry => entry.name.toLowerCase().includes(term));
    const frag = document.createDocumentFragment();
    for (const entry of shown) {
      const path = folder ? folder + "/" + entry.name : entry.name;
      const btn = node("button", null, "pf-row");
      btn.type = "button";
      btn.title = entry.name;
      btn.dataset.file = path;
      btn.setAttribute("aria-pressed", String(current === path));
      const icon = node("span", entry.dir ? "›" : "·");
      icon.setAttribute("aria-hidden", "true");
      btn.append(icon, node("span", entry.name), node("small", entry.dir ? "目录" : sizeOf(entry.size)));
      btn.addEventListener("click", () => entry.dir ? browse(path) : read(path));
      frag.append(btn);
    }
    if (shown.length) list.replaceChildren(frag);
    else hint(list, term ? "没有匹配的文件" : "没有可显示的文件");
    $(".pf-count").textContent = shown.length + " 项" +
      (truncated ? " · 目录过大，仅显示部分结果" : " · 已过滤隐藏项、敏感文件与链接");
  }

  function select(path) {
    current = path;
    $(".pf-file code").textContent = path || "文件预览";
    $(".pf-file code").title = path;
    info.textContent = "";
    copy.disabled = true;
    copy.textContent = "复制路径";
    for (const row of list.children) {
      if (row.dataset.file) row.setAttribute("aria-pressed", String(row.dataset.file === path));
    }
  }

  async function read(path) {
    const req = ++reading;
    select(path);
    hint(preview, "正在读取…");
    try {
      const file = await api.projectFilesPreview(token, path);
      if (!dialog.open || req !== reading) return;
      info.textContent = sizeOf(file.size);
      copy.disabled = false;
      renderPreview(preview, file);
    } catch (err) {
      if (dialog.open && req === reading) failed(err, preview);
    }
  }

  async function browse(path, file = "") {
    const req = ++browsing;
    ++reading;
    notice.hidden = true;
    main.hidden = revoke.hidden = false;
    entries = [];
    folder = path;
    location.textContent = location.title = "/" + path;
    up.disabled = home.disabled = !path;
    input.value = "";
    input.disabled = true;
    $(".pf-count").textContent = "";
    select("");
    hint(list, "正在读取…");
    hint(preview, "选择文件即可预览，不会发送给模型。");
    try {
      const data = await api.projectFilesList(token, path);
      if (!dialog.open || req !== browsing) return;
      entries = data.entries;
      truncated = data.truncated;
      input.disabled = false;
      draw();
      list.scrollTop = 0;
      if (file) await read(file);
    } catch (err) {
      if (dialog.open && req === browsing) failed(err, list);
    }
  }

  async function confirmRoot() {
    status("请在系统窗口中确认上方目录。只读权限仅在本次启动期间有效。", false);
    try {
      const grant = await api.projectFilesPick(root);
      if (!grant) {
        if (dialog.open) status("未授权。确认项目目录后即可只读浏览。", true);
        return;
      }
      if (!dialog.open || localPath(grant.root).toLowerCase() !== key || !grant.token) {
        if (grant.token) await api.projectFilesRevoke(grant.token).catch(() => {});
        if (dialog.open) status("所选目录与当前项目不一致。", true);
        return;
      }
      token = grant.token;
      granted.set(key, token);
      await browse(initial, target);
    } catch (err) {
      if (dialog.open) status(String(err?.message || err), true);
    }
  }

  retry.onclick = confirmRoot;
  $("[data-close]").onclick = () => dialog.close();
  up.onclick = () => browse(folder.split("/").slice(0, -1).join("/"));
  home.onclick = () => browse("");
  $("[data-reload]").onclick = () => browse(folder, current);
  input.oninput = draw;
  copy.onclick = async () => {
    const path = current;
    const req = reading;
    try {
      await api.copyText(path);
      if (req === reading) copy.textContent = "已复制";
    } catch {
      if (req === reading) copy.textContent = "复制失败";
    }
  };
  revoke.onclick = async () => {
    ++browsing;
    ++reading;
    revoke.disabled = true;
    try {
      await api.projectFilesRevoke(token);
      granted.delete(key);
      if (dialog.open) dialog.close();
    } catch (err) {
      hint(preview, "未能停止访问：" + String(err?.message || err));
      revoke.disabled = false;
    }
  };
  dialog.addEventListener("close", () => {
    dialog.remove();
    if (viewer === dialog) viewer = null;
  }, { once: true });
  document.body.append(dialog);
  dialog.showModal();
  if (token) await browse(initial, target);
  else await confirmRoot();
}

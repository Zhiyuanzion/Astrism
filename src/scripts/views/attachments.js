import { api } from "../api.js";
import { getAgentCapabilities } from "../chat-display.js";
import {
  BUILTIN_AGENT_DEFS,
  agentMaxImageBytes,
  agentShortName,
  agentSupportsAttachments,
} from "../../plugins/agents/shared.js";

const MiB = 1024 * 1024;
const MAX_FILES = 8;
const MAX_ONE = 8 * MiB;
const MAX_TOTAL = 20 * MiB;
const MAX_TEXT_PREVIEW = 65536;
const ID = /^[a-f0-9]{64}$/;
const RASTER = new Set(["image/png", "image/jpeg", "image/webp", "image/gif"]);
const SUPPORTED_ATTACHMENT_NAMES = BUILTIN_AGENT_DEFS.filter((d) => d.supportsAttachments)
  .map((d) => d.shortName || d.name)
  .join("、");
const nameMime = { png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", webp: "image/webp", gif: "image/gif" };
const thumbnails = new WeakMap();
export const NEW_FILES = Symbol("new-chat-files");

function node(tag, className, text) {
  const el = document.createElement(tag);
  if (className) el.className = className;
  if (text !== undefined) el.textContent = text;
  return el;
}

function button(className, title, label) {
  const b = node("button", className, label);
  b.type = "button";
  b.title = title;
  b.setAttribute("aria-label", title);
  return b;
}

function sizeLabel(size) {
  if (size >= MiB) return (size / MiB).toFixed(1) + " MiB";
  if (size >= 1024) return Math.ceil(size / 1024) + " KiB";
  return size + " B";
}

function ext(name) {
  return name.includes(".") ? name.split(".").pop().toLowerCase() : "";
}

function describe(file) {
  const kind = ext(file.name);
  const mime = Object.hasOwn(nameMime, kind) ? nameMime[kind] : file.type;
  return { name: file.name, size: file.size, mime, file };
}

function validation(files, agent, mode) {
  if (!files.length) return "";
  if (mode === "readonly") return "此终端已结束，不能上传文件。";
  const cap = getAgentCapabilities(agent);
  if (mode !== "terminal" && !agentSupportsAttachments(agent, cap)) {
    return `这个代理不支持附件。请选择 ${SUPPORTED_ATTACHMENT_NAMES}，或移除附件。`;
  }
  if (files.length > MAX_FILES) return "一条消息最多添加 8 个文件。";
  let total = 0;
  const maxImageBytes = agentMaxImageBytes(agent, cap);
  for (const item of files) {
    if (!item.size) return item.name + " 为空或无法读取，请选择普通文件。";
    if (item.size > MAX_ONE) return item.name + " 超过单文件上限 8 MiB。";
    if (item.name.length > 108 || /[\\/:*?"<>|\u0000-\u001F\u202A-\u202E\u2066-\u2069]/.test(item.name)) {
      return "文件名无效或过长，请重命名后添加。";
    }
    if (mode !== "terminal" && item.mime?.startsWith("image/") && !RASTER.has(item.mime) && ext(item.name) !== "svg") {
      return item.name + "：图片输入支持 PNG、JPEG、WebP 和 GIF。";
    }
    if (mode !== "terminal" && RASTER.has(item.mime) && maxImageBytes && item.size > maxImageBytes) {
      return `${agentShortName(agent)} 每张图片最多 ${Math.round(maxImageBytes / MiB)} MiB。`;
    }
    total += item.size;
  }
  return total > MAX_TOTAL ? "一条消息的附件合计最多 20 MiB。" : "";
}

function readBase64(blob) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).split(",")[1]);
    reader.onerror = reader.onabort = () => reject(new Error("读取失败，请确认本地文件仍存在。"));
    reader.readAsDataURL(blob);
  });
}

function decode(data) {
  const raw = atob(data);
  const bytes = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
  return bytes;
}

// Do not put multi-megabyte data URLs into the session store, DOM history,
// localStorage or model prompts. Only opaque, integrity-checked IDs cross turns.
export async function stageFiles(files, agent, terminal = false, cancelled = () => false) {
  const guard = () => {
    if (cancelled()) throw new Error("本轮已停止。附件准备已取消，未向代理发送消息。");
  };
  const reason = validation(files, agent, terminal ? "terminal" : "chat");
  if (reason) throw new Error(reason);
  const ids = [];
  for (const item of files) {
    guard();
    if (!item.id) {
      if (!item.file) throw new Error("附件已失效：" + item.name);
      const raw = await readBase64(item.file);
      guard();
      const result = await api.stageAttachment(item.name, raw);
      if (!ID.test(result?.id) || result.size !== item.size || result.name !== item.name) {
        throw new Error("未能确认文件完整性：" + item.name);
      }
      Object.assign(item, { id: result.id, mime: result.mime, path: result.path });
      delete item.file;
    }
    if (ids.includes(item.id)) throw new Error("重复文件：" + item.name + "。请编辑本条消息移除重复附件。");
    ids.push(item.id);
  }
  return ids;
}

function guessImageMime(name) {
  switch (ext(name)) {
    case "png": return "image/png";
    case "jpg":
    case "jpeg": return "image/jpeg";
    case "gif": return "image/gif";
    case "webp": return "image/webp";
    default: return "";
  }
}

function normalizeLocalPathKey(path) {
  return String(path || "").trim().replaceAll("\\", "/").toLowerCase();
}

function baseFileName(path) {
  const norm = String(path || "").trim().replaceAll("\\", "/");
  return norm.split("/").filter(Boolean).pop() || "image.png";
}

function parseCodexExternalAttachments(text) {
  if (!text.includes("<image ") && !text.startsWith("# Files mentioned by the user:")) {
    return { text, files: [] };
  }
  const files = [];
  const seen = new Set();
  const pushImage = (rawPath, explicitName = "") => {
    if (files.length >= MAX_FILES) return;
    const path = String(rawPath || "").trim();
    if (!path) return;
    const name = String(explicitName || "").trim() || baseFileName(path);
    const mime = guessImageMime(name) || guessImageMime(path);
    if (!mime) return;
    const key = normalizeLocalPathKey(path);
    if (seen.has(key)) return;
    seen.add(key);
    files.push({ id: "", name, mime, size: 0, path, external: true, imported: true });
  };

  let body = text;
  if (body.startsWith("# Files mentioned by the user:")) {
    const reqMatch = /\r?\n## My request:\r?\n/.exec(body);
    if (reqMatch) {
      const header = body.slice(0, reqMatch.index);
      body = body.slice(reqMatch.index + reqMatch[0].length);
      const sectionRe = /^## ([^\r\n:]+):\r?\n([^\r\n]+)(?:\r?\n([^\r\n]+))?/gm;
      let m;
      while ((m = sectionRe.exec(header)) !== null) {
        const fname = m[1].trim();
        const fpath = m[2].trim();
        const flag = (m[3] || "").trim();
        if (/^Image attachment:\s*true$/i.test(flag) || guessImageMime(fname) || guessImageMime(fpath)) {
          pushImage(fpath, fname);
        }
      }
    }
  }

  const imageTagRe = /(?:^|\r?\n)<image\s+name=\[Image #\d+\]\s+path="([^"]+)">\r?\n?<\/image>(?=\r?\n|$)/g;
  let stripped = body.replace(imageTagRe, (_, rawPath) => {
    pushImage(rawPath);
    return "";
  });
  stripped = stripped.trim();

  if (!files.length) return { text, files: [] };
  return { text: stripped || "请查看附件。", files };
}

// Only the user side of a transcript can have a Panel receipt. Never use a
// transcript-supplied filesystem path or data URL; ask Rust to verify the ID.
export function parseUserAttachments(raw) {
  const text = String(raw || "");
  if (!text.includes("[Panel附件:")) return parseCodexExternalAttachments(text);
  const lines = text.trimEnd().split(/\r?\n/);
  // Codex adds separate text items around each image. Only match wrappers
  // belonging to verified receipts below. Never open the path from the text.
  const wrappers = [];
  while (lines.length >= 2 && lines.at(-1).trim() === "</image>" && wrappers.length < MAX_FILES) {
    const tag = /^<image name=\[Image #\d+\] path="([^"]+)">$/.exec(lines.at(-2).trim());
    if (!tag) break;
    const path = tag[1].replaceAll("\\", "/");
    const match = /(?:^|\/)chat-attachments\/([a-f0-9]{64})\/([^/]+)$/.exec(path);
    if (!match) break;
    wrappers.unshift({id:match[1], name:match[2]});
    lines.splice(-2);
    while (lines.length && !lines.at(-1).trim()) lines.pop();
  }
  const files = [];
  while (lines.length && files.length < MAX_FILES) {
    const match = /^\[Panel附件:([a-f0-9]{64})\] (\{.*\})$/.exec(lines.at(-1));
    if (!match || match[2].length > 16384) break;
    try {
      const { name, mime, size, source } = JSON.parse(match[2]);
      if (!["image", "file"].includes(source) || typeof name !== "string" || !name || name.length > 108 ||
          !Number.isInteger(size) || size < 1 || size > MAX_ONE || typeof mime !== "string") break;
      files.unshift({ id: match[1], name, mime, size, imported: true });
      lines.pop();
    } catch { break; }
  }
  if (wrappers.some(w => !files.some(f => f.id === w.id && f.name === w.name && RASTER.has(f.mime)))) {
    return {text, files:[]};
  }
  return files.length ? { text: lines.join("\n") || "请查看附件。", files } : { text, files };
}

async function resolvePreview(item) {
  if (item.file) return { ...item, data: await readBase64(item.file) };
  if (item.data) return item;
  if (item.external && item.path) {
    const result = await api.readLocalImage(item.path);
    if (!result || !result.data || !RASTER.has(result.mime)) {
      throw new Error("无法读取本地图片缩略图。");
    }
    item.size = result.size || item.size;
    item.mime = result.mime || item.mime;
    return result;
  }
  if (!ID.test(item.id)) throw new Error("缺少文件内容。");
  const result = await api.readAttachment(item.id);
  if (!result || result.id !== item.id || result.name !== item.name || result.size !== item.size) {
    throw new Error("文件与历史记录不符，已阻止读取。");
  }
  return result;
}

function imageSrc(mime, data) {
  if (!RASTER.has(mime) || typeof data !== "string" || !/^[a-zA-Z0-9+/]+=*$/.test(data)) {
    throw new Error("图片格式无效。");
  }
  return "data:" + mime + ";base64," + data;
}

export async function showAttachmentPreview(item) {
  const dialog = node("dialog", "panel-file-view");
  const head = node("header");
  const label = node("strong", "", item.name);
  label.id = "attachment-preview-title";
  dialog.setAttribute("aria-labelledby", label.id);
  const close = button("panel-file-close", "关闭预览", "×");
  close.autofocus = true;
  close.onclick = () => dialog.close();
  head.append(label, close);
  const body = node("div", "panel-file-body", "正在读取…");
  const foot = node("footer");
  const status = node("span", "", item.size ? sizeLabel(item.size) : "本地图片");
  status.setAttribute("role", "status");
  foot.append(status);
  dialog.append(head, body, foot);
  document.body.append(dialog);
  dialog.addEventListener("close", () => dialog.remove(), { once: true });
  dialog.addEventListener("click", e => { if (e.target === dialog) dialog.close(); });
  dialog.showModal();
  try {
    const { name, mime, data, path, size } = await resolvePreview(item);
    if (!dialog.open) return;
    if (size) status.textContent = sizeLabel(size);
    body.replaceChildren();
    if (RASTER.has(mime)) {
      const image = node("img");
      image.alt = name;
      image.onerror = () => { body.textContent = "图片无法解码，请检查文件格式。"; };
      image.src = imageSrc(mime, data);
      body.append(image);
    } else {
      const bytes = decode(data);
      const sample = bytes.subarray(0, MAX_TEXT_PREVIEW);
      let content = null;
      if (!sample.includes(0) && mime !== "application/pdf") {
        try {
          content = new TextDecoder("utf-8", { fatal: true }).decode(sample, { stream: bytes.length > sample.length });
        } catch { /* binary or non-UTF-8 */ }
      }
      if (content === null) body.textContent = "不支持内嵌预览此格式。";
      else {
        body.append(node("pre", "", content));
        if (sample.length < bytes.length) status.textContent += " · 预览前 64 KiB";
      }
    }
    if (path) {
      const copy = button("btn btn-sm", "复制文件路径", "复制路径");
      copy.onclick = async () => {
        try { await api.copyText(path); status.textContent = "路径已复制"; }
        catch { status.textContent = path; }
      };
      foot.append(copy);
    }
    if (ID.test(item.id)) {
      const save = button("btn btn-sm btn-primary", "另存到下载目录，不覆盖同名文件", "保存到下载");
      save.onclick = async () => {
        save.disabled = true;
        try { status.textContent = "已保存至 " + await api.saveAttachment(item.id); }
        catch (e) { status.textContent = String(e?.message || e); save.disabled = false; }
      };
      foot.append(save);
    }
  } catch (e) {
    body.textContent = String(e?.message || e);
  }
}

async function thumbnail(item) {
  const src = await resolvePreview(item);
  const img = new Image();
  img.src = imageSrc(src.mime, src.data);
  await img.decode();
  const scale = Math.min(1, 164 / Math.max(img.width, img.height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(img.width * scale));
  canvas.height = Math.max(1, Math.round(img.height * scale));
  canvas.getContext("2d").drawImage(img, 0, 0, canvas.width, canvas.height);
  return canvas.toDataURL("image/png");
}

function loadThumbnail(el, item) {
  // Imported receipts can be numerous; read an image only when it is visible.
  const load = () => {
    if (!thumbnails.has(item)) thumbnails.set(item, thumbnail(item));
    thumbnails.get(item).then(url => {
      const img = node("img");
      img.alt = "";
      img.src = url;
      el.replaceChildren(img);
    }).catch(() => { thumbnails.delete(item); el.textContent = "图片"; });
  };
  if (!item.imported || !window.IntersectionObserver) return load();
  const observer = new IntersectionObserver(entries => {
    if (entries.some(x => x.isIntersecting)) { observer.disconnect(); load(); }
  });
  observer.observe(el);
}

function fileCard(item, remove) {
  const image = RASTER.has(item.mime);
  const wrap = node("div", "panel-file-card");
  const preview = button("panel-file-preview", "预览 " + item.name);
  preview.dataset.attachmentPreview = "";
  const icon = node("span", "panel-file-icon", image ? "图片" : (ext(item.name).slice(0, 5).toUpperCase() || "文件"));
  if (image) loadThumbnail(icon, item);
  preview.title = item.size ? (item.name + " · " + sizeLabel(item.size)) : (item.path || item.name);
  const text = node("b", "panel-file-label", item.name);
  preview.append(icon, text);
  preview.onclick = () => showAttachmentPreview(item);
  wrap.append(preview);
  if (remove) {
    const del = button("panel-file-remove", "移除 " + item.name, "×");
    del.dataset.attachmentRemove = "";
    del.onclick = remove;
    wrap.append(del);
  }
  return wrap;
}

export function mountMessageFiles(root, files, terminalPath) {
  if (!root || !files?.length) return;
  const strip = node("div", "panel-file-strip panel-file-sent");
  for (const file of files) strip.append(fileCard(file, null));
  root.insertBefore(strip, root.querySelector(".msg-actions"));
  if (terminalPath) {
    const copy = button("btn btn-sm", terminalPath, "复制终端路径");
    copy.onclick = async () => {
      try { await api.copyText(terminalPath); copy.textContent = "已复制"; }
      catch { copy.textContent = "复制失败"; }
    };
    strip.append(copy);
  }
}

// Editing a failed message must permit removing an unavailable or invalid
// attachment without changing another conversation's unsent draft.
export function mountEditFiles(editor, files, changed) {
  if (!files.length) return;
  const strip = node("div", "panel-file-strip");
  strip.dataset.attachmentEdit = "";
  editor.prepend(strip);
  const draw = () => {
    strip.replaceChildren(...files.map((item, index) => fileCard(item, () => {
      files.splice(index, 1);
      draw();
      changed();
      editor.querySelector("textarea")?.focus();
    })));
  };
  draw();
}

function transferFiles(transfer) {
  const files = Array.from(transfer?.files || []);
  return files.length ? files : Array.from(transfer?.items || [])
    .filter(i => i.kind === "file").map(i => i.getAsFile()).filter(Boolean);
}

export function createAttachments(container) {
  // One transient draft per conversation. Never write unsent content to disk.
  const drafts = new Map();
  const controls = new WeakMap();
  const current = new Map();

  function get(sid) { return drafts.get(sid) || []; }

  function redraw(state, error = "") {
    const { sid, agent, mode, add, picker, strip, status, card } = state;
    const files = get(sid);
    const terminal = mode === "terminal";
    const unsupported = !sid || mode === "readonly" || (!terminal && !agentSupportsAttachments(agent, getAgentCapabilities(agent)));
    add.disabled = picker.disabled = unsupported;
    add.title = unsupported
      ? (!sid || mode === "readonly" ? "当前会话只读" : `此代理不支持附件，请切换到 ${SUPPORTED_ATTACHMENT_NAMES}`)
      : terminal ? "上传文件到终端所在机器，不输入命令"
        : "添加文件或图片 · 支持拖入、粘贴截图 · 每个 8 MiB，合计 20 MiB";
    add.setAttribute("aria-label", add.title);
    strip.replaceChildren();
    files.forEach((item, i) => {
      strip.append(fileCard(item, () => {
        consume(sid, [item]);
        const next = strip.querySelectorAll("[data-attachment-remove]");
        (next[Math.min(i, next.length - 1)] || add).focus();
      }));
    });
    const reason = error || validation(files, agent, mode);
    status.textContent = reason;
    card.classList.toggle("is-terminal-upload", terminal && files.length > 0);
    const send = card.querySelector(".send-circle-btn");
    if (send && (terminal || send.id !== "herdr-send-btn")) {
      send.title = terminal && files.length > 0 ? `上传到终端 ${sid}，不发送文字` : "发送消息";
      send.setAttribute("aria-label", send.title);
    }
    card.dispatchEvent(new CustomEvent("attachment-change"));
  }

  function refresh(sid, msg) {
    const state = current.get(sid);
    if (state?.card.isConnected) redraw(state, msg);
  }

  function consume(sid, sent) {
    const remaining = get(sid).filter(f => !sent.includes(f));
    if (remaining.length) drafts.set(sid, remaining);
    else drafts.delete(sid);
    refresh(sid);
  }

  function move(from, to) {
    if (get(from).length) drafts.set(to, get(from));
    drafts.delete(from);
    refresh(from);
    refresh(to);
  }

  let pasteIndex = 0;
  function select(state, files, pasted = false) {
    if (!state.sid || !files.length) return;
    const proposed = get(state.sid).concat(files.map(file => {
      const item = describe(file);
      if (pasted && RASTER.has(item.mime) && /^(?:image|blob|clipboard)?(?:\.\w+)?$/i.test(file.name)) {
        const now = new Date();
        const stamp = [now.getFullYear(), now.getMonth()+1, now.getDate(), now.getHours(), now.getMinutes(), now.getSeconds()]
          .map(v => String(v).padStart(2,"0")).join("");
        item.name = `粘贴图片-${stamp.slice(0,8)}-${stamp.slice(8)}-${++pasteIndex}.${Object.keys(nameMime).find(k => nameMime[k] === item.mime)}`;
      }
      return item;
    }));
    const reason = validation(proposed, state.agent, state.mode);
    if (reason) return redraw(state, reason);
    drafts.set(state.sid, proposed);
    redraw(state);
    state.input.focus();
  }

  function mount(input) {
    const card = input.closest(".harness-composer-card");
    const add = button("panel-file-add", "添加文件或图片");
    add.dataset.attachmentAdd = "";
    add.innerHTML = '<svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m20.5 11-8.7 8.7a6 6 0 0 1-8.5-8.5l9.2-9.1a4 4 0 0 1 5.7 5.7l-9.1 9.1a2 2 0 0 1-2.9-2.8l8-8"/></svg>';
    const picker = node("input");
    picker.dataset.attachmentPicker = "";
    picker.hidden = true;
    picker.type = "file";
    picker.multiple = true;
    const strip = node("div", "panel-file-strip");
    strip.dataset.attachmentDraft = "";
    const status = node("div", "panel-file-status");
    status.setAttribute("role", "status");
    card.querySelector(".composer-foot-left").prepend(add, picker);
    input.before(strip, status);
    const state = { card, input, add, picker, strip, status };
    controls.set(input, state);
    let pickerSid;
    add.onclick = () => { pickerSid = state.sid; picker.click(); };
    picker.oncancel = () => { pickerSid = null; };
    picker.onchange = () => {
      const files = Array.from(picker.files || []);
      picker.value = "";
      if (pickerSid && pickerSid !== state.sid) redraw(state, "会话已切换，请在当前会话重新添加文件。");
      else select(state, files);
      pickerSid = null;
    };

    return state;
  }

  function bind(input, sid, agent, mode = "chat") {
    const state = controls.get(input) || mount(input);
    if (state.sid === sid && state.agent === agent && state.mode === mode) return;
    if (current.get(state.sid) === state) current.delete(state.sid);
    Object.assign(state, { sid, agent, mode });
    if (sid) current.set(sid, state);
    redraw(state);
  }

  function snapshot(sid) {
    const files = [...get(sid)];
    if (!files.length) return files;
    const state = current.get(sid);
    if (!state) return null;
    const reason = validation(files, state.agent, state.mode);
    if (reason) { redraw(state, reason); return null; }
    return files;
  }

  document.addEventListener("paste", e => {
    if (e.defaultPrevented || !container.getClientRects().length || document.querySelector("dialog[open]")) return;
    const files = transferFiles(e.clipboardData);
    if (!files.length) return;
    const direct = controls.get(e.target);
    if (!direct && e.target.closest?.("input, textarea, [contenteditable=true], [role=textbox]")) return;
    const visible = Array.from(current.values()).find(s => s.input.getClientRects().length && !s.input.disabled);
    const state = direct || visible;
    if (!state) return;
    e.preventDefault();
    select(state, files, true);
  });

  const dragTarget = e => {
    const newBox = e.target.closest(".new-chat-stage");
    const input = newBox?.querySelector("#new-chat-prompt") ||
      (e.target.closest("#herdr-chat-pane, #herdr-composer-wrap") && container.querySelector("#herdr-prompt-input"));
    return input && controls.get(input);
  };
  const hasFiles = e => Array.from(e.dataTransfer?.types || []).includes("Files") || e.dataTransfer?.files?.length;
  let dragging = null;
  const clear = () => { dragging?.classList.remove("is-file-drag"); dragging = null; };
  container.addEventListener("dragover", e => {
    if (!hasFiles(e)) return;
    e.preventDefault();
    const state = dragTarget(e);
    if (dragging !== state?.card) clear();
    if (state && !state.add.disabled) {
      dragging = state.card;
      dragging.classList.add("is-file-drag");
      e.dataTransfer.dropEffect = "copy";
    } else e.dataTransfer.dropEffect = "none";
  });
  container.addEventListener("dragleave", e => {
    if (!e.relatedTarget || !container.contains(e.relatedTarget)) clear();
  });
  container.addEventListener("drop", e => {
    clear();
    if (!hasFiles(e)) return;
    e.preventDefault();
    const state = dragTarget(e);
    if (state) select(state, transferFiles(e.dataTransfer));
  });
  return { bind, snapshot, consume, move, warn: refresh, has: sid => !!get(sid).length,
    restore(sid, files) { drafts.set(sid, [...files]); refresh(sid); } };
}


// A side conversation is local to its originating session. It never sends a
// main turn, modifies a main draft automatically, or subscribes to its stream.
import { renderSafeMarkdown } from "./herdr-messages.js";

export function installSideChat(container, { capture, send, cancel, selection, quote, copy }) {
  const button = container.querySelector("#herdr-sidechat-open");
  const panel = container.querySelector("#herdr-sidechat");
  const feed = panel.querySelector("[data-sidechat-feed]");
  const input = panel.querySelector("[data-sidechat-input]");
  const submit = panel.querySelector("[data-sidechat-send]");
  const stop = panel.querySelector("[data-sidechat-stop]");
  const restart = panel.querySelector("[data-sidechat-new]");
  const close = panel.querySelector("[data-sidechat-close]");
  const meta = panel.querySelector("[data-sidechat-meta]");
  const status = panel.querySelector("[data-sidechat-status]");
  const chats = new Map();
  let selected = null;

  function current() { return selected && chats.get(selected.id); }

  function paint() {
    const chat = current();
    button.hidden = !selected;
    button.setAttribute("aria-expanded", String(Boolean(chat?.open)));
    panel.hidden = !chat?.open;
    if (panel.hidden) return;
    meta.textContent = chat.loading ? "正在获取主会话快照…" :
      `${chat.model || "未选择模型"} · ${chat.snapshot.length} 条上下文 · 临时旁聊`;
    status.textContent = chat.error || (chat.busy ? "回答中…" : "");
    input.value = chat.draft;
    input.disabled = chat.loading || chat.busy || !chat.ready;
    submit.disabled = input.disabled || !input.value.trim();
    restart.disabled = chat.loading || chat.busy;
    stop.hidden = !chat.busy;
    stop.disabled = Boolean(chat.stopping);
    submit.hidden = chat.busy;
    feed.replaceChildren();
    if (!chat.history.length) {
      const empty = document.createElement("p");
      empty.className = "sidechat-empty";
      empty.textContent = "随时问个问题。这里使用打开时的主会话快照，可以只读核实项目，不会打断主任务。";
      feed.append(empty);
    }
    for (const message of chat.history) {
      const item = document.createElement("article");
      item.className = `sidechat-message is-${message.role}`;
      const title = document.createElement("strong");
      title.textContent = message.role === "user" ? "你" : "Aureole";
      const body = document.createElement("div");
      body.className = "md-body";
      if (message.role === "user") {
        body.textContent = message.text;
      } else {
        body.innerHTML = renderSafeMarkdown(message.text);
      }
      item.append(title, body);
      if (message.role === "assistant") {
        const actions = document.createElement("div");
        actions.className = "sidechat-actions";
        const add = document.createElement("button");
        add.type = "button";
        add.className = "btn btn-sm";
        add.textContent = "引用到主会话";
        add.addEventListener("click", () => {
          if (current() === chat && quote(message.text)) {
            status.textContent = "已引用到主会话草稿，未发送";
          } else {
            status.textContent = "主会话暂时无法编辑";
          }
        });
        actions.append(add);
        item.append(actions);
      }
      feed.append(item);
    }
    feed.scrollTop = feed.scrollHeight;
  }

  async function start(session) {
    const choice = selection(session);
    const chat = {
      open: true, loading: true, busy: false, ready: false,
      snapshot: [], history: [], draft: "", error: "",
      model: choice.model, thinking: choice.thinking,
    };
    chats.set(session.id, chat);
    paint();
    try {
      chat.snapshot = await capture(session);
      chat.ready = true;
    } catch (error) {
      chat.error = "无法获取上下文：" + String(error?.message || error);
    } finally {
      chat.loading = false;
      if (current() === chat) { paint(); if (chat.ready && chat.open) input.focus(); }
    }
  }

  async function ask() {
    const session = selected;
    const chat = current();
    const prompt = chat?.draft.trim();
    if (!session || !chat?.ready || chat.busy || !prompt) return;
    // Keep the failed question as a draft for retry, not as an extra history turn.
    chat.draft = "";
    chat.busy = true;
    chat.error = "";
    const history = chat.history.slice();
    chat.history.push({ role: "user", text: prompt });
    paint();
    try {
      const result = await send(session.id, chat.model, chat.thinking, chat.snapshot, history, prompt);
      if (!result?.reply?.trim()) throw new Error("模型未返回回答");
      chat.history.push({ role: "assistant", text: result.reply });
    } catch (error) {
      chat.history.pop();
      chat.draft = prompt;
      chat.error = String(error?.message || error);
    } finally {
      chat.busy = false;
      chat.stopping = false;
      if (current() === chat) { paint(); if (chat.open) input.focus(); }
    }
  }

  button.addEventListener("click", () => {
    if (!selected) return;
    const chat = current();
    if (!chat) { void start(selected); return; }
    chat.open = !chat.open;
    paint();
    if (chat.open && !input.disabled) input.focus();
  });
  close.addEventListener("click", () => {
    const chat = current();
    if (chat) chat.open = false;
    paint();
    (button.offsetHeight ? button : container.querySelector("#library-more"))?.focus();
  });
  restart.addEventListener("click", () => {
    if (selected && !current()?.busy && !current()?.loading) void start(selected);
  });
  input.addEventListener("input", () => {
    const chat = current();
    if (chat) chat.draft = input.value;
    submit.disabled = input.disabled || !input.value.trim();
  });
  input.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      void ask();
    }
  });
  submit.addEventListener("click", () => void ask());
  stop.addEventListener("click", async () => {
    const chat = current();
    if (!selected || !chat?.busy || chat.stopping) return;
    chat.stopping = true;
    stop.disabled = true;
    try { await cancel(selected.id); }
    catch (error) {
      chat.stopping = false;
      if (current() === chat) {
        status.textContent = String(error?.message || error);
        stop.disabled = false;
      }
    }
  });
  feed.addEventListener("click", event => {
    const code = event.target.closest("[data-msg-action='copy-code'], .md-code-copy");
    if (code) void copy(code, code.closest(".md-code-block")?.querySelector("pre code")?.textContent);
  });

  return {
    sync(session) {
      const previous = selected?.id || null;
      selected = session || null;
      // Main streaming events can trigger renderConversation frequently. Do
      // not rebuild the independent panel unless the origin really changes.
      if (previous !== (selected?.id || null)) paint();
    },
  };
}

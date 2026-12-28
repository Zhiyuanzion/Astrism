// Loaded by Playwright only. Exercise the real views, composer and event handlers.
import { api } from "/scripts/api.js";
import { store, notifyStore } from "/scripts/store.js";
import { provideService } from "/scripts/plugins/services.js";
import { initHerdrView } from "/scripts/views/herdr.js";

const sid = "chat-fixture";
const roomId = "room-fixture";
const frame = () => new Promise(requestAnimationFrame);
const agents = ["codex", "pi", "omp", "native"];
const markdown = i => [
  "### 记录 " + i,
  "检查 **项目**、`status` 和 [文件](./src/file.js)。",
  "", "- 一项变更", "- 另一个检查", "",
  "```js", "const id = " + i + ";", "```", "",
].join("\n");

export async function openFixture(scene, history) {
  const $ = selector => document.querySelector(selector);
  const handlers = new Map();
  api.listen = async (name, fn) => {
    if (!handlers.has(name)) handlers.set(name, new Set());
    const listeners = handlers.get(name);
    listeners.add(fn);
    return () => listeners.delete(fn);
  };
  function emit(name, payload) {
    const listeners = handlers.get(name);
    if (!listeners?.size) throw Error("No listener for " + name);
    for (const fn of listeners) fn({payload});
  }
  const owner = {phase: "active"};
  provideService(owner, "modelGateway", {models: [{id: "fixture"}], summary: () => "offline"});
  provideService(owner, "galaxia", {showTopbarButton: () => true});
  api.listAgentSessions = async () => [];
  api.herdrListUiWidgets = async () => [];
  const pending = [];
  api.stellaAskBrain = (message, _, {turnId}) => new Promise(resolve => pending.push({message, turnId, resolve}));
  api.herdrAgentSend = (id, message) => new Promise(resolve => pending.push({message, id, resolve}));
  const members = agents.map((agent_type, i) => ({
    id: "member-" + i, agent_type, display_name: "Agent " + i, status: "working",
  }));
  const messages = Array.from({length: history}, (_, i) => ({
    id: "m" + i, timestamp_ms: 1700000000000 + i,
    role: i % 2 ? "nexus" : "user", content: i % 2 ? markdown(i) : "检查任务 " + i,
  }));
  const room = {
    id: roomId, title: "Fixture", project_dir: "D:\\sample", members,
    messages: messages.map(({role, ...msg}, i) => ({
      ...msg, sender_type: role === "user" ? "user" : "agent",
      sender_name: members[i % 4].display_name, member_id: members[i % 4].id,
    })),
  };
  Object.assign(store.stella, {brain_model: "fixture", messages, swarm_rooms: [room]});
  store.herdr.agentSessions = Array.from({length: 64}, (_, i) => ({
    id: i ? "chat-" + i : sid, title: "Chat " + i, agent: agents[i % 4],
    cwd: "D:\\project" + (i % 24), agent_session_id: "hub-" + i,
    created_ms: i + 1, updated_ms: i + 1, status: "working",
  }));
  if (scene === "activity") {
    store.herdr.sessions = Array.from({length: 48}, (_, i) => ({
      id: "t" + i, title: "Terminal " + i, agent: agents[i % 4], is_live: true, activity: "idle",
    }));
  }
  store.herdr.logsBySession.set(sid, messages.map(({role, content, timestamp_ms}) => ({
    kind: role === "user" ? "prompt" : "assistant", content, timestamp_ms,
  })));
  const view = initHerdrView($("#view-herdr"));
  const swarm = ["swarm", "delegate", "snapshot"].includes(scene);
  if (swarm) view.openGalaxiaRoom(roomId);
  else if (scene === "stella" || scene === "galaxia") {
    $("#hub-chief-card").click();
    if (scene === "galaxia") $("#galaxia-open").click();
  } else await view.selectSession(sid);

  function submit(selector, value) {
    const input = $(selector);
    input.focus();
    input.value = value;
    input.dispatchEvent(new Event("input", {bubbles: true}));
    input.dispatchEvent(new KeyboardEvent("keydown", {key: "Enter", bubbles: true, cancelable: true}));
  }
  const log = (content, raw = {delta: true}, kind = "assistant") =>
    emit("herdr-log", {session_id: sid, kind, raw, content});
  const chief = payload => emit("stella-brain-delta", {turn_id: store.stella.brainTurnId, ...payload});
  const member = (i, payload) => emit("galaxia-delta", {room_id: roomId, member_id: members[i].id, ...payload});
  if (scene === "stella" || scene === "herdr") {
    submit(scene === "stella" ? "#chief-input" : "#herdr-prompt-input", "开始");
    await frame();
    if (!pending.length) throw Error("Composer did not reach the test transport");
  }
  if (scene === "herdr") {
    for (let i = 0; i < 18; ++i) log("done", {toolCallId: "id" + i, toolName: "read", phase: "end"}, "tool");
    log(Array.from({length: 100}, (_, i) => markdown(i)).join("\n") + "\n");
  }
  await document.fonts.ready;
  await Promise.allSettled(Array.from(document.images, img => img.decode()));
  await frame();
  await frame();
  const feed = $(swarm ? "#galaxia-feed" : scene === "stella" ? "#chief-feed" :
    scene === "galaxia" ? ".galaxia-stage" : "#herdr-chat-pane");
  if (!feed?.clientHeight || !feed.childElementCount) throw Error("Empty or hidden " + scene);
  const startRow = feed.querySelector(".stella-msg-row, .turn-user, .orbit-node");
  const streams = agents.map(() => "");
  function step(i, progress) {
    const k = i % 4;
    const text = " word" + i + " ";
    switch (scene) {
      case "stella": chief({delta: text, accumulated: streams[0] += text}); break;
      case "herdr": log(text); break;
      case "swarm": member(k, {accumulated: streams[k] += text}); break;
      case "delegate": emit("hub-delegate", {agent: agents[k], session_id: sid, phase: "update", text}); break;
      case "activity": emit("herdr-activity", {terminal: "t" + (i % 48), activity: i % 96 < 48 ? "working" : "done"}); break;
      case "snapshot":
        room.members[k].status = i % 8 < 4 ? "idle" : "working";
        emit("hub-stella-updated", {messages, swarm_rooms: [structuredClone(room)]});
        break;
      case "galaxia":
        store.herdr.agentSessions[i % 64].status = i % 128 < 64 ? "idle" : "working";
        notifyStore("herdr");
        break;
      case "scroll": feed.scrollTop = (1 - progress) * (feed.scrollHeight - feed.clientHeight); break;
      default: throw Error("Unexpected scene " + scene);
    }
  }
  async function run(frames, burst) {
    const longTasks = [];
    const tasks = new PerformanceObserver(list => longTasks.push(...list.getEntries()));
    tasks.observe({type: "longtask"});
    let removed = 0;
    const mutations = new MutationObserver(list => {
      for (const m of list) removed += m.removedNodes.length;
    });
    mutations.observe($("#view-herdr"), {childList: true, subtree: true});
    const intervals = [];
    // CDP ScriptDuration attributes rAF callbacks but misses async continuations.
    let start, last, sent;
    await new Promise((resolve, reject) => {
      let f = 0;
      function tick(now) {
        if (f) intervals.push(now - last);
        else start = now;
        last = now;
        if (f === frames) return resolve();
        try {
          sent = performance.now();
          for (let b = 0; b < burst; b++) step(f * burst + b, (f + 1) / frames);
          f++;
          requestAnimationFrame(tick);
        } catch (e) { reject(e); }
      }
      requestAnimationFrame(tick);
    });
    const stream = {stella: "#chief-feed .is-streaming", herdr: "[data-stream-parts]",
      galaxia: "#galaxia-feed .is-streaming", delegate: ".orch-delegate-row"}[scene];
    const marker = "word" + (frames * burst - 1);
    if (stream) {
      while (![...document.querySelectorAll(stream)].some(e => e.textContent.includes(marker))) {
        if (performance.now() - last > 2000) throw Error("Missing final output " + marker);
        await frame();
      }
    }
    const drain = performance.now() - sent;
    await frame();
    const elapsed = (await frame()) - start;
    longTasks.push(...tasks.takeRecords());
    tasks.disconnect();
    mutations.disconnect();
    intervals.sort((a, b) => a - b);
    return {
      elapsed, drain, p50: intervals[Math.ceil(frames / 2) - 1], p95: intervals[Math.ceil(frames * .95) - 1],
      max: intervals.at(-1), longTasks: longTasks.length, removed, keptRow: startRow?.isConnected ?? null,
      elements: document.getElementsByTagName("*").length,
    };
  }
  return {view, store, api, emit, feed, frame, submit, pending, chief, member, log, run, room, sid};
}

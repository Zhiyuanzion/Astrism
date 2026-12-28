async scene => {
  const {log, emit, frame, feed, sid, pending, store, api, chief, submit} = window.fixture;
  const $ = selector => document.querySelector(selector);
  const check = (ok, why) => { if (!ok) throw Error(why); };
  const select = node => {
    const selection = window.getSelection();
    selection.selectAllChildren(node);
    return selection.toString();
  };
  const copied = [];
  Object.defineProperty(navigator, "clipboard", {value: {writeText: async text => copied.push(text)}});
  const type = (input, value) => {
    input.focus();
    input.value = value;
    input.dispatchEvent(new Event("input", {bubbles: true}));
  };

  if (scene === "snapshot") {
    const {room, member} = window.fixture;
    const {subscribeStore} = await import("/scripts/store.js");
    const next = structuredClone(room);
    next.members[1].agent_type = next.members[0].agent_type;
    const hive = {id: "hive", hive: {status: "running"}, messages: []};
    const snapshot = time => emit("hub-stella-updated", {
      swarm_rooms: [structuredClone(next), {...hive, updated_at_ms: time, messages: next.messages.slice(0, time)}],
    });
    let paints = 0;
    const stop = subscribeStore(topic => { if (topic === "stella") ++paints; });
    member(0, {delta: "one"});
    member(1, {delta: "two"});
    snapshot(3);
    next.members[0].status = "waiting";
    snapshot(2);
    snapshot(1);
    const streams = store.stella.galaxiaStreaming[room.id];
    check(!streams["member-0"] && streams["member-1"] === "two", "Same-provider stream cleanup");
    check(store.stella.swarm_rooms[1].messages.length === 3, "Stale snapshot truncated hive history");
    check(!paints, "Snapshot repainted before the animation frame");
    await frame();
    check(paints === 1 && $("#galaxia-feed .is-streaming .md-body")?.textContent === "two",
      "Snapshot must paint the latest member stream once");
    stop();
  }

  if (scene === "swarm") {
    const {member, room} = window.fixture;
    const row = feed.querySelector(".stella-msg-row.is-bot");
    const selected = select(row.querySelector("h3"));
    feed.scrollTop = row.offsetHeight + 10;
    const top = row.getBoundingClientRect().top;
    const live = () => [...feed.querySelectorAll(".is-streaming")];
    const delegate = (agent, phase, text) => emit("hub-delegate", {agent, phase, text, session_id: sid});
    member(0, {delta: "ignore"});
    member(1, {delta: "concurrent"});
    member(0, {accumulated: "<!-- astrism:galaxia-room id=1 -->\n# Stable\n\nprogress"});
    member(0, {delta: "!"});
    delegate("codex", "end", "ready");
    check(!live().length && store.stella.galaxiaStreaming[room.id]["member-0"].endsWith("!"),
      "Burst must update the store synchronously and paint once on the next frame");
    await frame();
    const [first, second] = live();
    const heading = first.querySelector("h1");
    check(heading?.textContent === "Stable" && first.textContent.includes("progress!") &&
      second.textContent.includes("concurrent"), "Mixed member or hidden marker");
    const details = feed.querySelector(".orch-delegate-card details");
    check(details.parentNode.clientHeight >= details.offsetHeight, "Delegation clipped in a long feed");
    check(row.isConnected && selected && getSelection().toString() === selected, "Lost history selection");
    check(Math.abs(row.getBoundingClientRect().top - top) < 2, "Delegate shifted reading position");
    details.open = true;
    delegate("pi", "update", "<img src=x>");
    member(0, {delta: " continue"});
    member(1, {done: true});
    emit("galaxia-delta", {room_id: "other", agent_type: "pi", delta: "elsewhere"});
    await frame();
    check(first.isConnected && heading.isConnected && !second.isConnected && live().length === 1,
      "Finished or unrelated agent disturbed another stream");
    check(details.open && details.isConnected && !feed.querySelector(".orch-delegate-tail img"),
      "Collapsed details or injected delegate HTML");
    row.querySelector("[data-msg-copy]").click();
    row.querySelector("[data-copy-code]").click();
    check(copied[0] === room.messages[1].content && copied[1] === "const id = 1;", "Swarm copy");
    const input = $("#galaxia-input");
    api.galaxiaPostMessage = async () => { throw Error("Unexpected submit"); };
    type(input, "输入草稿");
    input.setSelectionRange(1, 3);
    input.dispatchEvent(new KeyboardEvent("keydown", {key: "Enter", isComposing: true}));
    feed.scrollTop = feed.scrollHeight;
    member(0, {delta: "\n\nmore\n\nlines"});
    await frame();
    check(feed.scrollHeight - feed.clientHeight - feed.scrollTop < 2, "Swarm stopped following");
    check(input === document.activeElement && input.value === "输入草稿" && input.selectionStart === 1 &&
      input.selectionEnd === 3 && input.validity.valid, "Swarm IME or selection");
    member(0, {done: true});
    await frame();
    check(!live().length && row.isConnected, "Last stream still visible");
  }

  if (scene === "stella") {
    const pane = $("#herdr-subpanel-pane");
    const msg = store.stella.messages[1];
    msg.plan = {status: "draft", steps: [{kind: "agent", target: "codex", payload: "plan"}]};
    msg.tool_traces = [{name: "read", status: "done"}];
    pane.__orchPaintFeed();
    const row = feed.querySelector('[data-msg-idx="1"]');
    const plan = row.querySelector("[data-step-field=payload]");
    const trace = row.querySelector("details");
    trace.open = true;
    type(plan, "edited");
    const selected = select(row.querySelector("h3"));
    feed.scrollTop = 23;
    const turn = pending[0].turnId;
    const tool = status => emit("stella-brain-tool", {turn_id: turn, id: "read", status, label: "lookup"});
    tool("running");
    chief({delta: "begin"});
    chief({accumulated: "replaced"});
    chief({delta: " end"});
    chief({turn_id: "stale", delta: "wrong"});
    check(store.stella.streamingText === "replaced end", "Turn routing must stay synchronous");
    await frame();
    const live = feed.querySelector(".is-streaming");
    check(live.textContent.includes("replaced end") && !live.textContent.includes("wrong"), "Stale delta");
    check(trace.open && trace.isConnected && plan.value === "edited", "Plan/trace reset");
    check(selected && getSelection().toString() === selected, "Lost historical selection");
    check(Math.abs(feed.scrollTop - 23) < 2, "Lost Stella scroll position");
    tool("done");
    chief({reset: true});
    await frame();
    check(live.querySelectorAll(".stella-tool-row.is-done").length === 1, "Tool state did not update");
    check(!live.textContent.includes("replaced") && live.textContent.includes("汇总"), "Stale reset");
    row.querySelector("[data-msg-copy]").click();
    row.querySelector("[data-copy-code]").click();
    check(copied[0] === msg.content && copied[1] === "const id = 1;", "Copy raw message and code");
    const input = $("#chief-input");
    const memo = $("#chief-drawer-body textarea");
    type(memo, "unsaved memo");
    type(input, "中文草稿");
    input.setSelectionRange(1, 3);
    input.dispatchEvent(new KeyboardEvent("keydown", {key: "Enter", isComposing: true}));
    const interrupts = [];
    api.stellaInterruptBrain = async id => { interrupts.push(id); return true; };
    input.dispatchEvent(new KeyboardEvent("keydown", {key: "Escape"}));
    check(interrupts.length === 1 && interrupts[0] === turn, "Interrupt targeted wrong turn");
    chief({delta: "stale frame"});
    const finish = (request, content) => request.resolve({state: {
      ...store.stella, messages: structuredClone([...store.stella.messages, {id: content, role: "nexus", content}]),
    }});
    finish(pending[0], "stopped");
    await frame();
    check(!live.isConnected && feed.textContent.includes("stopped"), "Queued frame resurrected an old turn");
    check(input === document.activeElement && input.value === "中文草稿" &&
      input.selectionStart === 1 && input.selectionEnd === 3, "Draft or caret lost on completion");
    check(row.isConnected && trace.open && plan.value === "edited", "Final snapshot discarded history");
    check(memo.isConnected && memo.value === "unsaved memo", "Drawer draft lost");
    submit("#chief-input", "next");
    submit("#chief-input", "steer");
    check(interrupts[1] === pending[1].turnId, "Steer interrupt");
    finish(pending[1], "partial");
    await frame();
    check(pending[2].message === "steer", "Steer dropped");
    chief({turn_id: pending[1].turnId, delta: "old"});
    chief({delta: "active"});
    await frame();
    check(feed.querySelector(".is-streaming .md-body").textContent === "active", "Turn isolation");
    finish(pending[2], "done");
    await frame();
    check($("#chief-stop-btn").hidden && !store.stella.thinking, "Stop controls not reset");
    const portrait = $(".chief-title-button");
    const bar = $(".harness-topbar");
    const settleBar = () => Promise.allSettled(bar.getAnimations().map(a => a.finished));
    const height = bar.offsetHeight;
    pane.__toggleChiefStarmap();
    await settleBar();
    check(!$("#stella-starmap-host").hidden && !portrait.offsetWidth &&
      bar.offsetHeight === 44, "Starmap header");
    $("#hub-chief-card").click();
    await settleBar();
    check($("#stella-starmap-host").hidden && portrait.offsetWidth &&
      bar.offsetHeight === height, "Stella header did not return");
  }

  if (scene === "herdr") {
    const {paintStreamingMarkdown, renderSafeMarkdown} = await import("/scripts/views/herdr-messages.js");
    const actual = document.createElement("div");
    const expected = document.createElement("div");
    for (const text of [
      "# 标题\r\n\r\n- 一\r\n- 二\r\n\r\n1. **项**\n\n> 引用\n> 2\n\n---\n\n尾部",
      "a\n\n```js\n<em>x</em>\n\n$$x$$\n```\n\nb\n\n```\n\nx",
      "p\n\nA | B\n--|--\n1 | 2\n\n[x](./a.js) [web](https://example.org)",
      "x\n\n$$\na\n\n+b\n$$\n\n\\[c\n\nd\\]\n\n$e$ **bold** `a` <img src=x>",
      "new\n\n```\nx\n```\n\n\u0000BLOCK_0\u0000\n\n\u0002FENCE_0\u0002",
      "reset\n\n🙂\n\n\nagain\n\n\n\n",
    ]) {
      for (let i = 0; i <= text.length; i++) {
        const chunk = text.slice(0, i);
        paintStreamingMarkdown(actual, chunk);
        expected.innerHTML = renderSafeMarkdown(chunk);
        check(actual.isEqualNode(expected), "Markdown diverged at " + JSON.stringify(chunk));
      }
    }
    const parts = $("[data-stream-parts]");
    const first = parts.querySelector("h3");
    const tool = parts.querySelector(".tl-tool-group");
    tool.open = true;
    const selected = select(first);
    feed.scrollTop = 15;
    log("more");
    log(" text");
    await frame();
    check(first.isConnected && selected && getSelection().toString() === selected, "Lost selection");
    check(tool.open && tool.isConnected, "Lost expanded tool group");
    check(Math.abs(feed.scrollTop - 15) < 2, "Scrolled away from history");
    log("fail", {toolName: "read", toolCallId: "id1", phase: "failed"}, "tool");
    await frame();
    check(tool.classList.contains("has-error"), "Stale tool status");
    log("earlier", {delta: true, beforeText: true}, "thinking");
    log("reset text", {complete: true});
    await frame();
    check(parts.lastElementChild.textContent === "reset text" && parts.querySelector(".tl-think-node"), "Late thinking");
    log("\n<oai-mem-cita");
    await frame();
    check(!parts.textContent.includes("<oai-mem"), "Partial citation exposed");
    log("tion><citation_entries>a:1|note=[ok]</citation_entries></oai-mem-citation>");
    await frame();
    check(parts.querySelector(".mem-sources")?.textContent.includes("a:1"), "Missing citation");
    const {activate} = await import("/plugins/iris/index.js");
    const {provideService} = await import("/scripts/plugins/services.js");
    activate({
      services: {provide: (key, val) => provideService({phase: "active"}, key, val)},
      settings: {get: () => ({}), onChange() {}}, commands: {register() {}}, status() {},
    });
    const markup = '<ui-checklist id="tasks">\n- [ ] first\n- [x] second\n</ui-checklist>';
    log(markup, {complete: true});
    await frame();
    check(parts.querySelector(".iris-root"), "Inline Iris rendering lost");
    log("text again", {complete: true});
    emit("hub-ui-render", {session_id: sid, widget_id: "widget", markup});
    await frame();
    const item = parts.querySelector(".iris-mcp-widget [data-iris-check-input]");
    check(item && !item.checked, "Missing Iris checklist");
    item.click();
    log("after widget", {delta: true, itemId: "new"});
    await frame();
    check(item.isConnected && item.checked, "Widget state lost on unrelated delta");
    pending[0].resolve({reply: "after widget"});
    await frame();
    check(!feed.querySelector("[data-stream]") && feed.textContent.includes("after widget"), "Final turn");
  }
}

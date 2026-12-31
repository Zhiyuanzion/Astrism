// Qoder-style vertical turn minimap / quick-jump rail for the chat scroll pane.

function cleanText(raw, maxLen = 280) {
  const normalized = String(raw || "").replace(/\s+/g, " ").trim();
  if (!normalized) return "";
  return normalized.length > maxLen ? normalized.slice(0, maxLen).trimEnd() + "…" : normalized;
}

function extractUserText(turnEl) {
  const body = turnEl.querySelector(".turn-user-body");
  return cleanText(body ? body.textContent : turnEl.textContent, 260);
}

function extractReplyText(turnEl) {
  const parts = [];
  let cursor = turnEl.nextElementSibling;
  while (cursor && !cursor.matches(".turn-user")) {
    if (cursor.matches(".turn-assistant")) {
      const mdBodies = cursor.querySelectorAll(".md-body");
      if (mdBodies.length) {
        for (const md of mdBodies) {
          const t = cleanText(md.textContent, 320);
          if (t) parts.push(t);
          if (parts.join(" ").length >= 300) break;
        }
      } else {
        const clone = cursor.cloneNode(true);
        for (const skip of clone.querySelectorAll(".step-details, .tl-tool-group, .msg-actions, .herdr-change-card, details")) {
          skip.remove();
        }
        const t = cleanText(clone.textContent, 320);
        if (t) parts.push(t);
      }
    }
    if (parts.join(" ").length >= 300) break;
    cursor = cursor.nextElementSibling;
  }
  return cleanText(parts.join(" "), 300);
}

export function installChatTurnRail(container) {
  const mainEl = container.querySelector(".harness-main");
  const chatPane = container.querySelector("#herdr-chat-pane");
  if (!mainEl || !chatPane) return null;

  const rail = document.createElement("nav");
  rail.className = "chat-turn-rail";
  rail.setAttribute("aria-label", "对话轮次快速跳转");
  rail.hidden = true;

  const popover = document.createElement("div");
  popover.className = "chat-turn-rail-popover";
  popover.hidden = true;
  popover.innerHTML = `<div class="chat-turn-rail-user"></div><div class="chat-turn-rail-reply"></div>`;
  const popUser = popover.querySelector(".chat-turn-rail-user");
  const popReply = popover.querySelector(".chat-turn-rail-reply");

  mainEl.append(rail, popover);

  let turns = [];
  let ticks = [];
  let activeIndex = -1;
  let hoveredIndex = -1;
  let rebuildRaf = 0;
  let scrollRaf = 0;
  let hideTimer = 0;

  function hidePopover() {
    hoveredIndex = -1;
    popover.hidden = true;
  }

  function showPopover(index, tickEl) {
    clearTimeout(hideTimer);
    const turnEl = turns[index];
    if (!turnEl || !turnEl.isConnected) return hidePopover();
    hoveredIndex = index;

    const userText = extractUserText(turnEl) || `第 ${index + 1} 轮`;
    const replyText = extractReplyText(turnEl);
    popUser.textContent = userText;
    popReply.textContent = replyText;
    popReply.hidden = !replyText;

    popover.hidden = false;
    const mainRect = mainEl.getBoundingClientRect();
    const paneRect = chatPane.getBoundingClientRect();
    const tickRect = tickEl.getBoundingClientRect();
    const popHeight = popover.offsetHeight || 160;
    const minTop = Math.max(8, paneRect.top - mainRect.top + 8);
    const maxTop = Math.max(minTop, paneRect.bottom - mainRect.top - popHeight - 8);
    const idealTop = tickRect.top - mainRect.top + tickRect.height / 2 - popHeight / 2;
    const top = Math.round(Math.min(maxTop, Math.max(minTop, idealTop)));
    popover.style.top = `${top}px`;
  }

  function updateActive() {
    scrollRaf = 0;
    if (rail.hidden || !turns.length) return;
    const paneRect = chatPane.getBoundingClientRect();
    const anchorY = paneRect.top + Math.min(96, paneRect.height * 0.22);
    let nextIdx = 0;
    for (let i = 0; i < turns.length; i++) {
      const rect = turns[i].getBoundingClientRect();
      if (rect.top <= anchorY) nextIdx = i;
      else break;
    }
    if (nextIdx !== activeIndex) {
      if (ticks[activeIndex]) ticks[activeIndex].classList.remove("is-active");
      activeIndex = nextIdx;
      if (ticks[activeIndex]) ticks[activeIndex].classList.add("is-active");
    }
  }

  function scheduleScrollSync() {
    if (!scrollRaf) scrollRaf = requestAnimationFrame(updateActive);
  }

  function positionRail() {
    const mainRect = mainEl.getBoundingClientRect();
    const paneRect = chatPane.getBoundingClientRect();
    if (!paneRect.height) return;
    const centerY = paneRect.top - mainRect.top + paneRect.height / 2;
    rail.style.top = `${Math.round(centerY)}px`;
    rail.style.maxHeight = `${Math.max(80, Math.round(paneRect.height - 28))}px`;
  }

  function rebuild() {
    rebuildRaf = 0;
    const paneVisible = !chatPane.classList.contains("is-hidden") && !chatPane.hidden && chatPane.offsetHeight > 0;
    const found = paneVisible
      ? Array.from(chatPane.querySelectorAll('.harness-feed > .turn-user[data-role="user"]'))
      : [];

    if (found.length < 2) {
      turns = [];
      ticks = [];
      activeIndex = -1;
      rail.hidden = true;
      rail.replaceChildren();
      hidePopover();
      return;
    }

    const sameNodes = found.length === turns.length && found.every((node, i) => node === turns[i]);
    if (!sameNodes) {
      turns = found;
      ticks = [];
      activeIndex = -1;
      const frag = document.createDocumentFragment();
      for (let i = 0; i < turns.length; i++) {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "chat-turn-tick";
        btn.setAttribute("aria-label", `跳转到第 ${i + 1} 轮`);
        btn.innerHTML = `<span class="chat-turn-tick-bar" aria-hidden="true"></span>`;
        btn.addEventListener("pointerenter", () => showPopover(i, btn));
        btn.addEventListener("focus", () => showPopover(i, btn));
        btn.addEventListener("click", () => {
          const target = turns[i];
          if (!target || !target.isConnected) return;
          const paneTop = chatPane.getBoundingClientRect().top;
          const targetTop = target.getBoundingClientRect().top;
          const nextScrollTop = Math.max(0, chatPane.scrollTop + (targetTop - paneTop) - 12);
          chatPane.scrollTo({ top: nextScrollTop, behavior: "smooth" });
          if (ticks[activeIndex]) ticks[activeIndex].classList.remove("is-active");
          activeIndex = i;
          btn.classList.add("is-active");
        });
        ticks.push(btn);
        frag.append(btn);
      }
      rail.replaceChildren(frag);
    }

    rail.hidden = false;
    positionRail();
    updateActive();
    if (hoveredIndex >= 0 && ticks[hoveredIndex]) {
      showPopover(hoveredIndex, ticks[hoveredIndex]);
    }
  }

  function scheduleRebuild() {
    if (!rebuildRaf) rebuildRaf = requestAnimationFrame(rebuild);
  }

  rail.addEventListener("pointerleave", () => {
    clearTimeout(hideTimer);
    hideTimer = setTimeout(hidePopover, 80);
  });
  rail.addEventListener("focusout", (e) => {
    if (!rail.contains(e.relatedTarget)) hidePopover();
  });

  chatPane.addEventListener("scroll", scheduleScrollSync, { passive: true });

  const mo = new MutationObserver(scheduleRebuild);
  mo.observe(chatPane, { childList: true, subtree: true, attributes: true, attributeFilter: ["class", "hidden"] });

  const ro = new ResizeObserver(() => {
    if (!rail.hidden) {
      positionRail();
      scheduleScrollSync();
    } else {
      scheduleRebuild();
    }
  });
  ro.observe(chatPane);

  scheduleRebuild();
  return { refresh: scheduleRebuild };
}

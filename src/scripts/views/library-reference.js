import {escapeHtml as esc} from "../store.js";
import {iconButton} from "./library-groups.js";

// A reference is a local snapshot. It is not a hidden prefix to the next turn.
// Only text explicitly quoted by the user goes to the editable composer.
export function installReference({container,open,openNew,read,quote,notify}) {
  const layout = container.querySelector(".herdr-layout");
  const side = document.createElement("aside");
  side.id = "library-reference";
  side.hidden = true;
  side.setAttribute("aria-label","对话参考");
  layout.append(side);
  let source, generation = 0;
  const fit = () => {
    if (side.hidden) return;
    const width = parseFloat(layout.style.getPropertyValue("--library-width")) || Math.min(306,Math.max(246,innerWidth/4));
    layout.classList.toggle("reference-narrow",layout.clientWidth-width < 720);
    container.querySelector("#library-toggle")?.setAttribute("aria-expanded",String(!layout.matches(".reference-narrow,.sidebar-closed")));
  };
  new ResizeObserver(fit).observe(layout);
  function close() {
    generation++;
    source=null;
    side.hidden = true;
    side.replaceChildren();
    layout.classList.remove("reference-visible","reference-narrow");
    container.querySelector("#library-toggle")?.setAttribute("aria-expanded",String(!layout.classList.contains("sidebar-closed")));
  }
  function show(row,create) {
    document.querySelector("#project-files-dock [data-close]")?.click();
    source=row;
    const current = ++generation;
    side.hidden=false;
    layout.classList.add("reference-visible");
    fit();
    side.innerHTML = `<header><strong>对话参考</strong>${iconButton("ref-refresh","更新参考内容","clock")}${iconButton("ref-close","关闭参考","close")}</header>
      <button type="button" id="library-origin" title="返回原对话">${esc(row.session.title)}</button>
      <small>${esc(row.project)} · ${esc(row.session.agent)}</small>
      <div class="reference-feed" tabindex="0">正在读取…</div>
      <p>只在本机展示。点击引用可将原文放入输入框。</p>`;
    const body = side.querySelector(".reference-feed");
    side.querySelector("#library-ref-close").onclick = close;
    side.querySelector("#library-ref-refresh").onclick = () => show(row,false);
    side.querySelector("#library-origin").onclick = () => {close();open(row.sid,true);};
    const load = read(row);
    if (create) openNew(row);
    load.then(messages => {
      if (current !== generation) return;
      if (!messages.length) {
        body.textContent = "还没有可引用的消息";
        return;
      }
      let start = messages.length;
      body.textContent = "";
      const more = document.createElement("button");
      more.className = "herdr-more";
      function draw() {
        const end=start;
        start = Math.max(0,start-25);
        const height=body.scrollHeight;
        const chunk=document.createDocumentFragment();
        for (let i=start;i<end;i++) {
          const m=messages[i];
          const article=document.createElement("article");
          article.innerHTML=`<div><strong>${m.role === "user" ? "我" : "助手"}</strong>
            <button type="button" data-quote="${i}" title="引用选中文字或此条消息">引用</button></div><div class="reference-body"></div>`;
          article.querySelector(".reference-body").textContent=m.text;
          chunk.append(article);
        }
        more.remove();
        body.prepend(chunk);
        if (start) {
          more.textContent="显示更早的消息 · "+start;
          body.prepend(more);
        }
        body.scrollTop=end===messages.length ? body.scrollHeight : body.scrollHeight-height;
      }
      more.type = "button";
      more.onclick = draw;
      draw();
      body.onclick = e => {
        const button = e.target.closest("[data-quote]");
        if (!button) return;
        const selection=window.getSelection();
        const article=button.closest("article");
        const selected=selection && article.contains(selection.anchorNode) && article.contains(selection.focusNode) ?
          selection.toString().trim() : "";
        const text = selected || messages[Number(button.dataset.quote)].text;
        if (!quote(text)) notify("请先打开可以输入消息的对话");
      };
      body.onmousedown = e => { if (e.target.closest("[data-quote]")) e.preventDefault(); };
    }).catch(error => {
      if (current === generation) body.textContent="读取失败 · "+String(error?.message || error);
    });
  }
  return {show,close,fit,source:() => source};
}

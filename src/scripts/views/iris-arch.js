import {createFeatures} from "./iris-features.js";
import { createFlow } from "./iris-flow.js";
import { api } from "../api.js";

const LAYER_ORDER = ["ui", "plugin", "service", "backend", "data", "other"];
const LAYER_LABELS = {
  ui: "前端视图 UI",
  plugin: "插件体系",
  service: "服务 / 桥接",
  backend: "Rust 后端命令",
  data: "状态 / 存储",
  other: "其他模块",
};
const LAYER_SHORT = {
  ui: "UI",
  plugin: "插件",
  service: "服务",
  backend: "后端",
  data: "数据",
  other: "其他",
};

const NODE_W = 188;
const NODE_H = 82;
const NODE_GAP_X = 28;
const NODE_GAP_Y = 20;
const BAND_PAD_X = 20;
const BAND_PAD_TOP = 30;
const BAND_PAD_BOT = 16;
const BAND_GAP_Y = 28;
const STAGE_PAD = 24;
const EDIT_PULSE_MS = 12_000;

function el(tag, text, className) {
  const node = document.createElement(tag);
  if (text != null) node.textContent = text;
  if (className) node.className = className;
  return node;
}

function svgEl(tag, attrs = {}) {
  const node = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [k, v] of Object.entries(attrs)) {
    node.setAttribute(k, String(v));
  }
  return node;
}

function normalizePath(p) {
  return String(p || "").replaceAll("\\", "/").replace(/\/+$/, "");
}

function relativeToRoot(absOrRel, root) {
  const cleanPath = normalizePath(absOrRel);
  const cleanRoot = normalizePath(root);
  if (!cleanPath) return "";
  if (cleanRoot && cleanPath.toLowerCase().startsWith(cleanRoot.toLowerCase() + "/")) {
    return cleanPath.slice(cleanRoot.length + 1);
  }
  return cleanPath.replace(/^\.\/+/, "");
}

function computeLayout(nodes, activeLayer, searchTerm) {
  const term = searchTerm.trim().toLowerCase();
  const visible = nodes.filter((n) => {
    if (activeLayer !== "all" && n.layer !== activeLayer) return false;
    if (!term) return true;
    const hay = [n.name, n.dir, n.summary, ...(n.files || []), ...(n.key_exports || [])]
      .join(" ")
      .toLowerCase();
    return hay.includes(term);
  });

  const byLayer = new Map();
  for (const layer of LAYER_ORDER) {
    const group = visible.filter((n) => n.layer === layer);
    if (group.length) byLayer.set(layer, group);
  }

  // Choose balanced column count per band so layout stays compact & legible.
  let maxCols = 1;
  for (const group of byLayer.values()) {
    const cols = Math.min(4, Math.max(1, Math.ceil(Math.sqrt(group.length * 1.6))));
    if (cols > maxCols) maxCols = cols;
  }
  const innerW = maxCols * NODE_W + (maxCols - 1) * NODE_GAP_X;
  const stageW = Math.max(460, STAGE_PAD * 2 + BAND_PAD_X * 2 + innerW);

  const positions = new Map();
  const bands = [];
  let cursorY = STAGE_PAD;

  for (const [layer, group] of byLayer.entries()) {
    const cols = Math.min(maxCols, group.length);
    const rows = Math.ceil(group.length / cols);
    const bandH = BAND_PAD_TOP + rows * NODE_H + Math.max(0, rows - 1) * NODE_GAP_Y + BAND_PAD_BOT;
    bands.push({
      layer,
      label: LAYER_LABELS[layer] || layer,
      y: cursorY,
      height: bandH,
    });

    for (let i = 0; i < group.length; i++) {
      const r = Math.floor(i / cols);
      const c = i % cols;
      const itemsInRow = r === rows - 1 ? group.length - r * cols : cols;
      const rowW = itemsInRow * NODE_W + (itemsInRow - 1) * NODE_GAP_X;
      const rowStartX = Math.round((stageW - rowW) / 2);
      const x = rowStartX + c * (NODE_W + NODE_GAP_X);
      const y = cursorY + BAND_PAD_TOP + r * (NODE_H + NODE_GAP_Y);
      positions.set(group[i].id, { x, y, w: NODE_W, h: NODE_H });
    }
    cursorY += bandH + BAND_GAP_Y;
  }

  const stageH = Math.max(320, cursorY - BAND_GAP_Y + STAGE_PAD);
  return { visible, bands, positions, stageW, stageH };
}

function edgeCurve(fromPos, toPos) {
  const fromCx = fromPos.x + fromPos.w / 2;
  const toCx = toPos.x + toPos.w / 2;
  const sameBand = Math.abs(fromPos.y - toPos.y) < 12;

  if (sameBand) {
    const y = fromPos.y;
    const x1 = fromCx;
    const x2 = toCx;
    const lift = 34 + Math.min(50, Math.abs(x2 - x1) * 0.14);
    const c1x = x1 + (x2 - x1) * 0.25;
    const c2x = x1 + (x2 - x1) * 0.75;
    return {
      d: `M ${x1} ${y} C ${c1x} ${y - lift}, ${c2x} ${y - lift}, ${x2} ${y}`,
      lx: (x1 + x2) / 2,
      ly: y - lift * 0.78,
    };
  }

  const goingDown = toPos.y > fromPos.y;
  const x1 = fromCx;
  const y1 = goingDown ? fromPos.y + fromPos.h : fromPos.y;
  const x2 = toCx;
  const y2 = goingDown ? toPos.y : toPos.y + toPos.h;
  const dy = Math.max(36, Math.abs(y2 - y1) * 0.45);
  const c1y = goingDown ? y1 + dy : y1 - dy;
  const c2y = goingDown ? y2 - dy : y2 + dy;
  return {
    d: `M ${x1} ${y1} C ${x1} ${c1y}, ${x2} ${c2y}, ${x2} ${y2}`,
    lx: (x1 + x2) / 2,
    ly: (y1 + y2) / 2,
  };
}

export function mountIrisArch(container, {
  cwd = "",
  onOpenFile = null,
  onToggleExpand = null,
  isExpanded = false,
  initialFlow = null,
} = {}) {
  let currentCwd = cwd;
  let graph = null;
  let loading = false;
  let aiBusy = false;
  let errorMsg = "";
  let activeLayer = "all";
  let selectedId = "";
  let hoveredId = "";
  let destroyed = false;
  let scale = 1;
  let panX = 0;
  let panY = 0;
  let stageW = 600;
  let stageH = 400;
  let unlistenIntent = null;
  const liveEdits = new Map(); // nodeId -> { reason, agent, timer }

  const root = el("div", null, "iris-arch-root");

  // Toolbar
  const toolbar = el("div", null, "iris-arch-toolbar");
  const filterWrap = el("div", null, "iris-arch-filters");
  const filterBtns = new Map();
  for (const [id, label] of [
    ["all", "全部"],
    ["ui", "UI"],
    ["plugin", "插件"],
    ["service", "服务"],
    ["backend", "后端"],
    ["data", "数据"],
  ]) {
    const btn = el("button", label, "iris-arch-pill" + (id === "all" ? " is-active" : ""));
    btn.type = "button";
    btn.onclick = () => {
      activeLayer = id;
      for (const [k, b] of filterBtns.entries()) b.classList.toggle("is-active", k === id);
      renderGraph();
      fitToViewport();
    };
    filterBtns.set(id, btn);
    filterWrap.append(btn);
  }

  const searchInput = el("input", null, "iris-arch-search");
  searchInput.type = "search";
  searchInput.placeholder = "搜索组件 / 文件…";
  searchInput.setAttribute("aria-label", "搜索架构组件");
  searchInput.oninput = () => renderGraph();

  const actions = el("div", null, "iris-arch-actions");
  const rescanBtn = el("button", "重新扫描", "iris-arch-btn");
  rescanBtn.type = "button";
  rescanBtn.title = "强制重新静态扫描项目目录";
  rescanBtn.onclick = () => void (view==="features"?features.load():load({ forceRefresh: true, useAi: false }));

  const aiBtn = el("button", "AI 语义标注", "iris-arch-btn is-primary");
  aiBtn.type = "button";
  aiBtn.title = "调用 Magpie 为组件与依赖边生成中文语义标注（离线时自动保留静态结果）";
  aiBtn.onclick = () => void load({ forceRefresh: true, useAi: true });

  let expandBtn = null;
  if (typeof onToggleExpand === "function") {
    expandBtn = el("button", isExpanded ? "还原" : "全屏展开", "iris-arch-btn");
    expandBtn.type = "button";
    expandBtn.title = isExpanded ? "关闭全屏视图" : "在大窗口中展开架构图";
    expandBtn.onclick = () => onToggleExpand(view==="features"?{mode:"features"}:flow.state());
  }

  actions.append(rescanBtn, aiBtn);
  if (expandBtn) actions.append(expandBtn);
  let view=initialFlow?.mode || "features";
  const modes=el("div", null, "if-tabs");
  const setView=(next)=>{
    view=next;
    for(const b of modes.children)b.setAttribute("aria-pressed",String(b.dataset.viewId===view));
    const legacy=view==="deps";
    filterWrap.hidden=searchInput.hidden=aiBtn.hidden=body.hidden=!legacy;
    flow.root.hidden=legacy||view==="features";
    features.root.hidden=view!=="features";
    renderMeta();
  };
  for(const [id,title] of [["features","项目功能"],["map","模块关系"],["flow","调用链"],["deps","目录依赖"]]){
    const b=el("button",title,"if-tab");b.type="button";b.dataset.viewId=id;
    b.onclick=()=>{
      setView(id);
      if(id==="features"){if(!features.root.childElementCount)void features.load();return;}
      if(!graph&&!loading)void load();
      if(id==="deps"){renderGraph();renderInspector();fitToViewport();}
      else flow.setMode(id);
    };
    modes.append(b);
  }
  toolbar.append(modes, filterWrap, searchInput, actions);

  // Meta bar
  const metaBar = el("div", null, "iris-arch-meta");
  const metaText = el("span", "准备扫描项目组件架构…");
  const metaBadges = el("div", null, "iris-arch-meta-badges");
  metaBar.append(metaText, metaBadges);

  // Body (viewport + inspector)
  const body = el("div", null, "iris-arch-body");
  const viewport = el("div", null, "iris-arch-viewport");
  const stage = el("div", null, "iris-arch-stage");
  const emptyOverlay = el("div", null, "iris-arch-empty");
  viewport.append(stage, emptyOverlay);

  const zoomCtrl = el("div", null, "iris-arch-zoom");
  const zoomOut = el("button", "−", "");
  zoomOut.type = "button";
  zoomOut.title = "缩小";
  const zoomVal = el("span", "100%", "iris-arch-zoom-val");
  const zoomIn = el("button", "+", "");
  zoomIn.type = "button";
  zoomIn.title = "放大";
  const zoomFit = el("button", "适配", "");
  zoomFit.type = "button";
  zoomFit.title = "适配画布";
  zoomOut.onclick = () => zoomBy(0.85);
  zoomIn.onclick = () => zoomBy(1.18);
  zoomFit.onclick = () => fitToViewport();
  zoomCtrl.append(zoomOut, zoomVal, zoomIn, zoomFit);
  viewport.append(zoomCtrl);

  const inspector = el("aside", null, "iris-arch-inspector");
  inspector.hidden = true;

  body.append(viewport, inspector);
  const flow=createFlow({open:onOpenFile,initial:initialFlow?.mode==="features"?null:initialFlow,onState:s=>{
    if(view!=="features"&&view!=="deps"&&view!==s.mode)setView(s.mode);
  }});
  const features=createFeatures({cwd:()=>currentCwd,open:onOpenFile,trace:async(file,line)=>{
    const project=currentCwd;
    if(!graph)await load();
    if(destroyed||project!==currentCwd)return;
    if(!flow.openAt(file,line))throw Error("静态调用图未收录这处依据；请直接查看源码。");
    setView("flow");flow.draw();
  }});
  root.append(toolbar, metaBar, body,flow.root,features.root);
  setView(view);
  container.replaceChildren(root);

  function applyTransform() {
    stage.style.transform = `translate(${panX}px, ${panY}px) scale(${scale})`;
    zoomVal.textContent = Math.round(scale * 100) + "%";
  }

  function zoomBy(factor, cx, cy) {
    const rect = viewport.getBoundingClientRect();
    const ox = cx ?? rect.width / 2;
    const oy = cy ?? rect.height / 2;
    const next = Math.max(0.32, Math.min(2.2, scale * factor));
    const ratio = next / scale;
    panX = ox - (ox - panX) * ratio;
    panY = oy - (oy - panY) * ratio;
    scale = next;
    applyTransform();
  }

  function fitToViewport() {
    const rect = viewport.getBoundingClientRect();
    if (!rect.width || !rect.height || !stageW || !stageH) return;
    const sx = (rect.width - 24) / stageW;
    const sy = (rect.height - 24) / stageH;
    scale = Math.max(0.38, Math.min(1.05, Math.min(sx, sy)));
    panX = Math.round((rect.width - stageW * scale) / 2);
    panY = Math.round(Math.max(12, (rect.height - stageH * scale) / 2));
    applyTransform();
  }

  // Pan interactions
  let panning = false;
  let startX = 0;
  let startY = 0;
  let origPanX = 0;
  let origPanY = 0;

  viewport.addEventListener("pointerdown", (e) => {
    if (e.button !== 0 || e.target.closest(".iris-arch-node, .iris-arch-zoom")) return;
    panning = true;
    startX = e.clientX;
    startY = e.clientY;
    origPanX = panX;
    origPanY = panY;
    viewport.classList.add("is-panning");
    viewport.setPointerCapture(e.pointerId);
  });
  viewport.addEventListener("pointermove", (e) => {
    if (!panning) return;
    panX = origPanX + (e.clientX - startX);
    panY = origPanY + (e.clientY - startY);
    applyTransform();
  });
  viewport.addEventListener("pointerup", () => {
    if (!panning) return;
    panning = false;
    viewport.classList.remove("is-panning");
  });
  viewport.addEventListener("pointercancel", () => {
    panning = false;
    viewport.classList.remove("is-panning");
  });
  viewport.addEventListener("click", (e) => {
    if (e.target.closest(".iris-arch-node, .iris-arch-zoom")) return;
    if (selectedId) {
      selectedId = "";
      renderInspector();
      updateFocusClasses();
    }
  });
  viewport.addEventListener("wheel", (e) => {
    e.preventDefault();
    const rect = viewport.getBoundingClientRect();
    const factor = e.deltaY < 0 ? 1.1 : 0.91;
    zoomBy(factor, e.clientX - rect.left, e.clientY - rect.top);
  }, { passive: false });

  function renderMeta() {
    metaBadges.replaceChildren();
    if(view==="features"){metaText.textContent=currentCwd||"未选择项目";metaText.title=metaText.textContent;return;}
    if (loading) {
      metaText.textContent = aiBusy ? "正在扫描并调用 AI 生成中文语义标注…" : "正在分析源码调用关系…";
      return;
    }
    if (errorMsg) {
      metaText.textContent = errorMsg;
      return;
    }
    if (!graph) {
      metaText.textContent = currentCwd ? "点击「重新扫描」生成架构图" : "未选择项目目录";
      return;
    }
    const nCount = graph.nodes?.length || 0;
    const eCount = graph.edges?.length || 0;
    metaText.textContent = `${nCount} 组件 · ${eCount} 依赖 · ${graph.total_files || 0} 文件 · ${graph.total_loc || 0} 行`;
    if(view!=="deps"){
      metaText.textContent="静态分析 · "+(graph.flow?.points?.length||0)+" 个节点 · "+(graph.flow?.links?.length||0)+" 处关联";
      metaText.title="根据源码中的函数调用、跨端命令和同名事件推导。动态绑定和实际运行分支可能不同。";
      if(graph.flow?.partial)metaBadges.append(el("span","部分结果","iris-arch-chip"));
    }
    if (graph.ai_annotated) {
      metaBadges.append(el("span", "AI 标注", "iris-arch-chip is-ai"));
    }
    if (graph.dirty) {
      metaBadges.append(el("span", "代码已变更", "iris-arch-chip is-dirty"));
    }
    if (graph.truncated) {
      metaBadges.append(el("span", "前 600 文件", "iris-arch-chip"));
    }
  }

  let edgeRefs = []; // { from, to, path, label }
  let nodeRefs = new Map(); // id -> DOM node

  function updateFocusClasses() {
    const focusId = selectedId || hoveredId;
    const connected = new Set();
    if (focusId) connected.add(focusId);

    for (const er of edgeRefs) {
      er.path.classList.remove("is-in", "is-out", "is-dim");
      er.label.classList.remove("is-visible");
      if (!focusId) continue;
      if (er.from === focusId) {
        er.path.classList.add("is-out");
        er.label.classList.add("is-visible");
        connected.add(er.to);
      } else if (er.to === focusId) {
        er.path.classList.add("is-in");
        er.label.classList.add("is-visible");
        connected.add(er.from);
      } else {
        er.path.classList.add("is-dim");
      }
    }

    for (const [id, nodeEl] of nodeRefs.entries()) {
      nodeEl.classList.toggle("is-selected", id === selectedId);
      nodeEl.classList.toggle("is-neighbor", Boolean(focusId && id !== focusId && connected.has(id)));
      nodeEl.classList.toggle("is-dim", Boolean(focusId && !connected.has(id)));
    }
  }

  function renderInspector() {
    if (view!=="deps"||!selectedId || !graph) {
      inspector.hidden = true;
      inspector.replaceChildren();
      return;
    }
    const node = (graph.nodes || []).find((n) => n.id === selectedId);
    if (!node) {
      inspector.hidden = true;
      inspector.replaceChildren();
      return;
    }

    const head = el("div", null, "iris-arch-insp-head");
    const info = el("div");
    info.append(
      el("div", node.name, "iris-arch-insp-title"),
      el("div", `${LAYER_SHORT[node.layer] || node.layer} · ${node.dir} · ${node.file_count} 文件 · ${node.loc} 行`, "iris-arch-insp-sub")
    );
    const closeBtn = el("button", "×", "pf-icon-btn");
    closeBtn.type = "button";
    closeBtn.title = "关闭详情";
    closeBtn.onclick = () => {
      selectedId = "";
      renderInspector();
      updateFocusClasses();
    };
    head.append(info, closeBtn);

    const inspBody = el("div", null, "iris-arch-insp-body");

    const sumSec = el("div", null, "iris-arch-insp-section");
    sumSec.append(
      el("h4", "模块职责"),
      el("p", node.summary || "暂无职责说明", "iris-arch-insp-summary")
    );
    inspBody.append(sumSec);

    if (node.key_exports?.length) {
      const expSec = el("div", null, "iris-arch-insp-section");
      expSec.append(el("h4", "核心导出"));
      const chips = el("div", null, "iris-arch-exports");
      for (const exp of node.key_exports) chips.append(el("span", exp, "iris-arch-export-chip"));
      expSec.append(chips);
      inspBody.append(expSec);
    }

    const incoming = (graph.edges || []).filter((e) => e.to === node.id);
    const outgoing = (graph.edges || []).filter((e) => e.from === node.id);

    if (incoming.length) {
      const inSec = el("div", null, "iris-arch-insp-section");
      inSec.append(el("h4", `被以下组件依赖 (${incoming.length})`));
      const list = el("div", null, "iris-arch-link-list");
      for (const e of incoming) {
        const targetNode = (graph.nodes || []).find((n) => n.id === e.from);
        const btn = el("button", null, "iris-arch-link-item");
        btn.type = "button";
        btn.append(
          el("span", targetNode?.name || e.from, "iris-arch-link-name"),
          el("span", `${e.relation} · ${e.count}`, "iris-arch-link-meta")
        );
        btn.onclick = () => focusNode(e.from);
        list.append(btn);
      }
      inSec.append(list);
      inspBody.append(inSec);
    }

    if (outgoing.length) {
      const outSec = el("div", null, "iris-arch-insp-section");
      outSec.append(el("h4", `依赖以下组件 (${outgoing.length})`));
      const list = el("div", null, "iris-arch-link-list");
      for (const e of outgoing) {
        const targetNode = (graph.nodes || []).find((n) => n.id === e.to);
        const btn = el("button", null, "iris-arch-link-item");
        btn.type = "button";
        btn.append(
          el("span", targetNode?.name || e.to, "iris-arch-link-name"),
          el("span", `${e.relation} · ${e.count}`, "iris-arch-link-meta")
        );
        btn.onclick = () => focusNode(e.to);
        list.append(btn);
      }
      outSec.append(list);
      inspBody.append(outSec);
    }

    if (node.files?.length) {
      const fileSec = el("div", null, "iris-arch-insp-section");
      fileSec.append(el("h4", `源码文件 (${node.files.length})`));
      const list = el("div", null, "iris-arch-link-list");
      for (const f of node.files) {
        const shortName = f.startsWith(node.dir + "/") ? f.slice(node.dir.length + 1) : f;
        const btn = el("button", null, "iris-arch-link-item");
        btn.type = "button";
        btn.title = f;
        btn.append(
          el("span", shortName, "iris-arch-link-name"),
          el("span", "打开", "iris-arch-link-meta")
        );
        btn.onclick = () => {
          if (typeof onOpenFile === "function") onOpenFile(f);
        };
        list.append(btn);
      }
      fileSec.append(list);
      inspBody.append(fileSec);
    }

    inspector.replaceChildren(head, inspBody);
    inspector.hidden = false;
  }

  function focusNode(id) {
    selectedId = id;
    renderInspector();
    updateFocusClasses();
  }

  function applyLiveEditBadges() {
    for (const [id, nodeEl] of nodeRefs.entries()) {
      nodeEl.classList.remove("is-editing");
      nodeEl.querySelectorAll(".iris-arch-live-badge, .iris-arch-live-tip").forEach((x) => x.remove());
      const edit = liveEdits.get(id);
      if (!edit) continue;
      nodeEl.classList.add("is-editing");
      nodeEl.append(el("span", `编辑中 · ${edit.agent || "Agent"}`, "iris-arch-live-badge"));
      if (edit.reason) {
        nodeEl.append(el("div", edit.reason, "iris-arch-live-tip"));
      }
    }
  }

  function renderGraph() {
    if(view!=="deps")return;
    stage.replaceChildren();
    edgeRefs = [];
    nodeRefs = new Map();

    if (loading && !graph) {
      emptyOverlay.hidden = false;
      emptyOverlay.replaceChildren(el("span", aiBusy ? "正在进行 AI 语义标注…" : "正在扫描项目源码与依赖…"));
      return;
    }
    if (errorMsg && !graph) {
      emptyOverlay.hidden = false;
      emptyOverlay.replaceChildren(el("span", errorMsg));
      return;
    }
    const allNodes = graph?.nodes || [];
    if (!allNodes.length) {
      emptyOverlay.hidden = false;
      emptyOverlay.replaceChildren(el("span", "未发现可分析的源码组件"));
      return;
    }

    const layout = computeLayout(allNodes, activeLayer, searchInput.value);
    if (!layout.visible.length) {
      emptyOverlay.hidden = false;
      emptyOverlay.replaceChildren(el("span", "没有匹配当前筛选条件的组件"));
      return;
    }
    emptyOverlay.hidden = true;
    stageW = layout.stageW;
    stageH = layout.stageH;
    stage.style.width = stageW + "px";
    stage.style.height = stageH + "px";

    // Layer background bands
    for (const band of layout.bands) {
      const bandEl = el("div", null, "iris-arch-band");
      bandEl.style.top = band.y + "px";
      bandEl.style.height = band.height + "px";
      bandEl.append(el("span", band.label, "iris-arch-band-label"));
      stage.append(bandEl);
    }

    // SVG edges layer
    const svg = svgEl("svg", {
      class: "iris-arch-svg",
      width: stageW,
      height: stageH,
      viewBox: `0 0 ${stageW} ${stageH}`,
    });
    const defs = svgEl("defs");
    const marker = svgEl("marker", {
      id: "iris-arch-arrow",
      viewBox: "0 0 10 10",
      refX: 8,
      refY: 5,
      markerWidth: 6,
      markerHeight: 6,
      orient: "auto-start-reverse",
    });
    marker.append(svgEl("path", { d: "M 0 1.5 L 8.5 5 L 0 8.5 z", fill: "context-stroke" }));
    defs.append(marker);
    svg.append(defs);

    const visibleIds = new Set(layout.visible.map((n) => n.id));
    for (const e of graph.edges || []) {
      if (!visibleIds.has(e.from) || !visibleIds.has(e.to)) continue;
      const p1 = layout.positions.get(e.from);
      const p2 = layout.positions.get(e.to);
      if (!p1 || !p2) continue;
      const curve = edgeCurve(p1, p2);
      const path = svgEl("path", {
        d: curve.d,
        class: "iris-arch-edge",
        "marker-end": "url(#iris-arch-arrow)",
      });
      const label = svgEl("text", {
        x: curve.lx,
        y: curve.ly,
        "text-anchor": "middle",
        class: "iris-arch-edge-label",
      });
      label.textContent = `${e.relation || "依赖"} · ${e.count}`;
      svg.append(path, label);
      edgeRefs.push({ from: e.from, to: e.to, path, label });
    }
    stage.append(svg);

    // Component node cards
    for (const node of layout.visible) {
      const pos = layout.positions.get(node.id);
      const card = el("button", null, "iris-arch-node");
      card.type = "button";
      card.dataset.layer = node.layer || "other";
      card.dataset.id = node.id;
      card.style.left = pos.x + "px";
      card.style.top = pos.y + "px";
      card.style.width = pos.w + "px";
      card.style.height = pos.h + "px";

      const head = el("div", null, "iris-arch-node-head");
      head.append(
        el("span", node.name, "iris-arch-node-title"),
        el("span", `${node.file_count}f`, "iris-arch-node-stat")
      );
      card.append(
        head,
        el("div", node.dir, "iris-arch-node-dir"),
        el("div", node.summary, "iris-arch-node-summary")
      );

      card.addEventListener("pointerenter", () => {
        hoveredId = node.id;
        updateFocusClasses();
      });
      card.addEventListener("pointerleave", () => {
        if (hoveredId === node.id) {
          hoveredId = "";
          updateFocusClasses();
        }
      });
      card.addEventListener("click", (e) => {
        e.stopPropagation();
        focusNode(node.id);
      });

      nodeRefs.set(node.id, card);
      stage.append(card);
    }

    applyLiveEditBadges();
    updateFocusClasses();
  }

  function highlightPath(rawPath, reason = "", agent = "") {
    if (!graph?.nodes?.length || !rawPath) return;
    const rel = relativeToRoot(rawPath, currentCwd).toLowerCase();
    if (!rel) return;
    flow.highlight(rel);
    let matched = null;
    for (const node of graph.nodes) {
      if ((node.files || []).some((f) => f.toLowerCase() === rel)) {
        matched = node;
        break;
      }
    }
    if (!matched) {
      let bestLen = 0;
      for (const node of graph.nodes) {
        const d = normalizePath(node.dir).toLowerCase();
        if (d && d !== "(root)" && (rel.startsWith(d + "/") || rel === d) && d.length > bestLen) {
          matched = node;
          bestLen = d.length;
        }
      }
    }
    if (!matched) return;

    const prev = liveEdits.get(matched.id);
    if (prev?.timer) clearTimeout(prev.timer);
    const timer = setTimeout(() => {
      liveEdits.delete(matched.id);
      if (!destroyed) applyLiveEditBadges();
    }, EDIT_PULSE_MS);
    liveEdits.set(matched.id, {
      reason: String(reason || "").slice(0, 100),
      agent: String(agent || "Agent"),
      timer,
    });
    applyLiveEditBadges();
  }

  let generation=0;
  async function load({ forceRefresh = false, useAi = false } = {}) {
    if (!currentCwd || destroyed) return;
    const request=++generation;
    loading = true;
    aiBusy = useAi;
    errorMsg = "";
    rescanBtn.disabled = true;
    aiBtn.disabled = true;
    renderMeta();
    renderGraph();

    try {
      const data = await api.irisScanProjectArch(currentCwd, { forceRefresh, useAi });
      if (destroyed||request!==generation) return;
      graph = data;
      flow.setData(data);
      if (selectedId && !(data?.nodes || []).some((n) => n.id === selectedId)) {
        selectedId = "";
      }
      loading = false;
      aiBusy = false;
      renderMeta();
      renderGraph();
      renderInspector();
      requestAnimationFrame(() => {
        if (!destroyed) fitToViewport();
      });
    } catch (err) {
      if (destroyed||request!==generation) return;
      loading = false;
      aiBusy = false;
      errorMsg = String(err?.message || err);
      if(!graph)flow.setData({});
      renderMeta();
      renderGraph();
    } finally {
      if (!destroyed&&request===generation) {
        rescanBtn.disabled = false;
        aiBtn.disabled = false;
      }
    }
  }

  const onTrail = ({ detail }) => {
    if (!destroyed && detail?.path && detail.cwd === currentCwd) {
      highlightPath(detail.path, detail.reason, detail.agent);
    }
  };
  window.addEventListener("trail:highlight", onTrail);
  unlistenIntent = () => window.removeEventListener("trail:highlight", onTrail);

  if (currentCwd) void (view==="features"?features.load():load());
  else renderMeta();

  return {
    root,
    refresh(force = true) {
      return view==="features"?features.load():load({ forceRefresh: force, useAi: false });
    },
    setCwd(nextCwd) {
      if (nextCwd === currentCwd) return;
      generation++;
      features.invalidate();
      flow.setData(null);
      currentCwd = nextCwd;
      graph = null;
      selectedId = "";
      renderInspector();
      if (currentCwd) void (view==="features"?features.load():load());
      else {
        renderMeta();
        renderGraph();
      }
    },
    highlightPath,
    destroy() {
      destroyed = true;
      features.destroy();flow.destroy();
      for (const edit of liveEdits.values()) {
        if (edit?.timer) clearTimeout(edit.timer);
      }
      liveEdits.clear();
      if (typeof unlistenIntent === "function") unlistenIntent();
    },
  };
}

export function openArchModal(cwd, { onOpenFile = null, initialFlow = null } = {}) {
  const existing = document.querySelector(".iris-arch-dialog");
  if (existing) existing.close();

  const dlg = el("dialog", null, "iris-arch-dialog");
  dlg.setAttribute("aria-label", "项目功能与调用关系");

  const head = el("div", null, "iris-arch-dialog-head");
  const title = el("strong", "Iris 项目功能与调用关系");
  const pathCode = el("code", cwd);
  pathCode.dir = "ltr";
  pathCode.title = cwd;
  const closeBtn = el("button", "关闭", "iris-arch-btn");
  closeBtn.type = "button";
  closeBtn.onclick = () => dlg.close();
  head.append(title, pathCode, closeBtn);

  const body = el("div", null, "iris-arch-dialog-body");
  dlg.append(head, body);

  const controller = mountIrisArch(body, {
    cwd,
    isExpanded: true,
    initialFlow,
    onToggleExpand: () => dlg.close(),
    onOpenFile: (relPath,line) => {
      dlg.close();
      if (typeof onOpenFile === "function") onOpenFile(relPath,line);
    },
  });

  dlg.addEventListener("close", () => {
    controller.destroy();
    dlg.remove();
  }, { once: true });

  document.body.append(dlg);
  dlg.showModal();
  return dlg;
}

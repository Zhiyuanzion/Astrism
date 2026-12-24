import {
  escapeHtml,
  formatBytes,
  formatSpeed,
} from "../../scripts/store.js";

const STATUS_META = {
  active: { label: "下载中", cls: "is-active" },
  waiting: { label: "等待中", cls: "is-waiting" },
  paused: { label: "已暂停", cls: "is-waiting" },
  complete: { label: "已完成", cls: "is-complete" },
  error: { label: "出错", cls: "is-error" },
  removed: { label: "已移除", cls: "is-error" },
};

function statusMeta(status) {
  return STATUS_META[status] || { label: status || "未知", cls: "" };
}

function formatEta(totalLength, completedLength, speed) {
  const total = Number(totalLength) || 0;
  const done = Number(completedLength) || 0;
  const spd = Number(speed) || 0;
  if (total <= 0 || done >= total || spd <= 0) return "";
  const secs = Math.ceil((total - done) / spd);
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  const remS = secs % 60;
  if (mins < 60) return `${mins}m ${remS}s`;
  const hrs = Math.floor(mins / 60);
  const remM = mins % 60;
  if (hrs < 24) return `${hrs}h ${remM}m`;
  const days = Math.floor(hrs / 24);
  return `${days}d ${hrs % 24}h`;
}

function formatRelativeTime(ms) {
  const ts = Number(ms) || 0;
  if (!ts) return "未知时间";
  const diff = Math.max(0, Date.now() - ts);
  const sec = Math.floor(diff / 1000);
  if (sec < 60) return "刚刚";
  const min = Math.floor(sec / 60);
  if (min < 60) return `${min} 分钟前`;
  const hr = Math.floor(min / 60);
  if (hr < 24) return `${hr} 小时前`;
  const day = Math.floor(hr / 24);
  if (day < 30) return `${day} 天前`;
  const d = new Date(ts);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

function formatFullDateTime(ms) {
  const ts = Number(ms) || 0;
  if (!ts) return "";
  const d = new Date(ts);
  const pad = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

function parseUriLines(raw) {
  return String(raw || "")
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
}

function inferFilenameFromUri(uri) {
  const clean = String(uri || "").trim();
  if (!clean || clean.startsWith("magnet:")) return "";
  try {
    const seg = decodeURIComponent(clean.split("?")[0].split("#")[0].split("/").filter(Boolean).pop() || "");
    return seg.length <= 160 ? seg : "";
  } catch {
    return clean.split("?")[0].split("/").filter(Boolean).pop() || "";
  }
}

export const createState = () => ({
  online: false,
  error: "",
  stat: {
    download_speed: 0,
    upload_speed: 0,
    num_active: 0,
    num_waiting: 0,
    num_stopped: 0,
  },
  active: [],
  waiting: [],
  stopped: [],
  history: [],
  filter: "all",
  historyStatus: "all",
  historyQuery: "",
});

export function initAria2View(ctx, state) {
  const container = ctx.root;
  const urlDefault = ctx.manifest.fields.find((f) => f.key === "url").default;
  container.innerHTML = `
    <div class="view-header">
      <div class="view-title-group">
        <span class="view-title">aria2 本地下载控制</span>
        <span class="status-badge" id="aria2-status-badge"><span class="status-dot"></span>等待连接</span>
      </div>
      <div class="aria2-header-actions">
        <span class="aria2-global-speed" id="aria2-global-stat">↓ 0 B/s · ↑ 0 B/s</span>
        <button class="btn btn-sm btn-primary" id="aria2-new-btn">新建下载</button>
        <button class="btn btn-sm" id="aria2-unpause-all-btn">全部继续</button>
        <button class="btn btn-sm" id="aria2-pause-all-btn">全部暂停</button>
        <button class="btn btn-sm" id="aria2-purge-btn" title="清理 aria2 列表中的已完成/出错记录（持久化历史不受影响）">清理已停</button>
        <button class="btn btn-sm" id="aria2-cfg-toggle-btn">设置</button>
      </div>
    </div>

    <form class="inline-config-bar inline-config-bar-wide is-hidden" id="aria2-inline-cfg">
      <div class="inline-field">
        <label for="aria2-inline-url">aria2 RPC 地址</label>
        <input class="input input-mono" id="aria2-inline-url" type="url" placeholder="http://127.0.0.1:6800/jsonrpc" />
      </div>
      <div class="inline-field">
        <label for="aria2-inline-secret">rpc-secret (Key)</label>
        <div class="secret-input-wrap">
          <input class="input input-mono" id="aria2-inline-secret" type="password" placeholder="留空表示未启用 secret" />
          <button class="btn btn-sm" type="button" id="aria2-secret-toggle">显示</button>
        </div>
      </div>
      <div class="inline-field">
        <label for="aria2-inline-dir">默认下载文件夹 (dir)</label>
        <div class="aria2-dir-input-wrap">
          <input class="input input-mono" id="aria2-inline-dir" type="text" placeholder="留空使用 aria2 默认目录" />
          <button class="btn btn-sm" type="button" id="aria2-inline-pick-dir">浏览</button>
        </div>
      </div>
      <div class="inline-field">
        <label for="aria2-inline-split">默认线程数 (split)</label>
        <input class="input input-mono" id="aria2-inline-split" type="number" min="1" max="64" value="16" />
      </div>
      <div class="inline-config-actions">
        <button class="btn btn-sm" type="button" id="aria2-inline-test">测试连接</button>
        <button class="btn btn-sm btn-primary" type="submit" id="aria2-inline-save">保存并应用</button>
        <button class="btn btn-sm" type="button" id="aria2-inline-close">收起</button>
      </div>
      <div class="inline-test-status is-hidden" id="aria2-inline-test-status"></div>
    </form>

    <div class="offline-banner is-hidden" id="aria2-offline-banner">
      <span id="aria2-offline-msg"></span>
      <div style="display:flex;gap:6px;">
        <button class="btn btn-sm" id="aria2-offline-cfg-btn">配置 Key / 地址</button>
        <button class="btn btn-sm" id="aria2-retry-btn">重试</button>
      </div>
    </div>

    <div class="aria2-toolbar">
      <div class="aria2-add-row">
        <input class="input input-mono" id="aria2-uri-input" type="text" placeholder="粘贴 HTTP / HTTPS / Magnet 下载链接并回车添加..." />
        <button class="btn btn-primary" id="aria2-add-btn">添加任务</button>
      </div>
      <div class="aria2-tabs-row">
        <div class="tab-group" id="aria2-filter-tabs">
          <button class="tab-btn is-active" data-filter="all">全部 (<span id="cnt-all">0</span>)</button>
          <button class="tab-btn" data-filter="active">活跃 (<span id="cnt-active">0</span>)</button>
          <button class="tab-btn" data-filter="waiting">等待 (<span id="cnt-waiting">0</span>)</button>
          <button class="tab-btn" data-filter="complete">已完成 (<span id="cnt-complete">0</span>)</button>
          <button class="tab-btn" data-filter="error">出错 (<span id="cnt-error">0</span>)</button>
          <button class="tab-btn" data-filter="history">历史 (<span id="cnt-history">0</span>)</button>
        </div>
        <div style="display:flex;align-items:center;gap:8px;">
          <label class="toggle-check" title="开启后将在拦截到外部新下载任务或快速添加时弹出下载确认窗">
            <input type="checkbox" id="aria2-confirm-intercept" />
            <span>新下载确认弹窗</span>
          </label>
          <button class="btn btn-sm" id="aria2-refresh-btn">立即刷新</button>
        </div>
      </div>
    </div>

    <div class="aria2-history-bar is-hidden" id="aria2-history-bar">
      <div class="aria2-history-left">
        <input class="input aria2-history-search" id="aria2-history-search" type="search" placeholder="搜索历史文件名、目录或链接..." />
        <div class="aria2-pill-group" id="aria2-history-status-pills">
          <button class="aria2-pill is-active" type="button" data-hstatus="all">全部</button>
          <button class="aria2-pill" type="button" data-hstatus="complete">已完成</button>
          <button class="aria2-pill" type="button" data-hstatus="error">失败</button>
          <button class="aria2-pill" type="button" data-hstatus="removed">已移除</button>
        </div>
      </div>
      <div class="aria2-history-actions">
        <button class="btn btn-sm" type="button" id="aria2-history-clear-failed">清理失败记录</button>
        <button class="btn btn-sm btn-danger" type="button" id="aria2-history-clear-all">清空历史</button>
      </div>
    </div>

    <div class="view-scroll">
      <div class="task-list" id="aria2-task-list"></div>
    </div>

    <div class="aria2-toast" id="aria2-toast" role="status" aria-live="polite"></div>

    <!-- Download & Intercept Confirmation Modal -->
    <div class="hub-modal-backdrop is-hidden" id="aria2-confirm-modal">
      <div class="hub-modal aria2-modal" role="dialog" aria-modal="true" aria-labelledby="aria2-modal-title">
        <div class="hub-modal-head">
          <div class="aria2-modal-head-left">
            <h4 id="aria2-modal-title">新建下载任务</h4>
            <span class="aria2-queue-badge is-hidden" id="aria2-modal-queue"></span>
          </div>
          <button class="icon-mini-btn" type="button" id="aria2-modal-x" aria-label="关闭">✕</button>
        </div>

        <!-- Add / New Mode Body -->
        <div id="aria2-modal-add-body" style="display:flex;flex-direction:column;gap:10px;">
          <div class="inline-field">
            <div class="aria2-field-meta">
              <label for="aria2-modal-uris">下载链接（支持每行一个批量添加）</label>
              <span class="aria2-uri-count" id="aria2-modal-uri-count"></span>
            </div>
            <textarea class="input input-mono aria2-modal-textarea" id="aria2-modal-uris" placeholder="粘贴 HTTP / HTTPS / Magnet / FTP 链接，每行一条..."></textarea>
          </div>

          <div class="inline-field" id="aria2-modal-out-field">
            <label for="aria2-modal-out">自定义文件名 (out，可选)</label>
            <input class="input input-mono" id="aria2-modal-out" type="text" placeholder="留空自动使用远程文件名" />
          </div>

          <div class="inline-field">
            <label for="aria2-modal-dir">保存到文件夹 (dir)</label>
            <div class="aria2-dir-input-wrap">
              <input class="input input-mono" id="aria2-modal-dir" type="text" placeholder="留空使用默认下载目录" />
              <button class="btn btn-sm" type="button" id="aria2-modal-pick-dir">浏览</button>
            </div>
            <div class="aria2-dir-chips" id="aria2-modal-dir-chips"></div>
          </div>

          <div class="subpanel-form-grid">
            <div class="inline-field">
              <label for="aria2-modal-split">分片线程数 (split)</label>
              <input class="input input-mono" id="aria2-modal-split" type="number" min="1" max="64" value="16" />
            </div>
            <div class="inline-field">
              <label for="aria2-modal-limit">限速 (可选，如 2M / 500K)</label>
              <input class="input input-mono" id="aria2-modal-limit" type="text" placeholder="留空不限速" />
            </div>
          </div>

          <details class="aria2-advanced" id="aria2-modal-advanced">
            <summary>高级选项（请求头 / 添加后暂停）</summary>
            <div class="aria2-advanced-body">
              <div class="inline-field">
                <label for="aria2-modal-referer">Referer</label>
                <input class="input input-mono" id="aria2-modal-referer" type="text" placeholder="https://example.com/" />
              </div>
              <div class="inline-field">
                <label for="aria2-modal-ua">User-Agent</label>
                <input class="input input-mono" id="aria2-modal-ua" type="text" placeholder="自定义 User-Agent" />
              </div>
              <div class="inline-field">
                <label for="aria2-modal-cookie">Cookie</label>
                <input class="input input-mono" id="aria2-modal-cookie" type="text" placeholder="key=value; ..." />
              </div>
              <label class="toggle-check">
                <input type="checkbox" id="aria2-modal-pause" />
                <span>添加后先保持暂停状态</span>
              </label>
            </div>
          </details>
        </div>

        <!-- Intercept Mode Body -->
        <div id="aria2-modal-intercept-body" class="is-hidden" style="display:flex;flex-direction:column;gap:10px;">
          <p class="aria2-intercept-hint">检测到外部推送的新下载任务，已自动暂停等待确认：</p>
          <div class="aria2-intercept-card">
            <div class="aria2-intercept-row">
              <span class="aria2-intercept-label">文件名</span>
              <span class="aria2-intercept-val" id="aria2-intercept-name"></span>
            </div>
            <div class="aria2-intercept-row">
              <span class="aria2-intercept-label">大小</span>
              <span class="aria2-intercept-val" id="aria2-intercept-size"></span>
            </div>
            <div class="aria2-intercept-row">
              <span class="aria2-intercept-label">保存目录</span>
              <span class="aria2-intercept-val" id="aria2-intercept-dir"></span>
            </div>
            <div class="aria2-intercept-row" id="aria2-intercept-uri-row">
              <span class="aria2-intercept-label">来源链接</span>
              <span class="aria2-intercept-val" id="aria2-intercept-uri"></span>
            </div>
          </div>
        </div>

        <div class="aria2-modal-foot-split">
          <div>
            <button class="btn btn-sm is-hidden" type="button" id="aria2-modal-keep-paused">保持暂停</button>
          </div>
          <div class="aria2-modal-foot-right">
            <button class="btn btn-sm btn-danger" type="button" id="aria2-modal-cancel">取消</button>
            <button class="btn btn-sm is-hidden" type="button" id="aria2-modal-confirm-all">全部确认</button>
            <button class="btn btn-sm btn-primary" type="button" id="aria2-modal-confirm">确认开始</button>
          </div>
        </div>
      </div>
    </div>

    <!-- Task / History Detail Modal -->
    <div class="hub-modal-backdrop is-hidden" id="aria2-detail-modal">
      <div class="hub-modal aria2-modal" role="dialog" aria-modal="true" aria-labelledby="aria2-detail-title">
        <div class="hub-modal-head">
          <h4 id="aria2-detail-title">任务详情</h4>
          <button class="icon-mini-btn" type="button" id="aria2-detail-x" aria-label="关闭">✕</button>
        </div>
        <div class="aria2-detail-grid" id="aria2-detail-body"></div>
        <div class="hub-modal-foot" id="aria2-detail-foot"></div>
      </div>
    </div>
  `;

  const statusBadge = container.querySelector("#aria2-status-badge");
  const globalStatEl = container.querySelector("#aria2-global-stat");
  const offlineBanner = container.querySelector("#aria2-offline-banner");
  const offlineMsg = container.querySelector("#aria2-offline-msg");
  const uriInput = container.querySelector("#aria2-uri-input");
  const addBtn = container.querySelector("#aria2-add-btn");
  const newBtn = container.querySelector("#aria2-new-btn");
  const unpauseAllBtn = container.querySelector("#aria2-unpause-all-btn");
  const pauseAllBtn = container.querySelector("#aria2-pause-all-btn");
  const purgeBtn = container.querySelector("#aria2-purge-btn");
  const refreshBtn = container.querySelector("#aria2-refresh-btn");
  const retryBtn = container.querySelector("#aria2-retry-btn");
  const filterTabsEl = container.querySelector("#aria2-filter-tabs");
  const taskListEl = container.querySelector("#aria2-task-list");
  const confirmInterceptEl = container.querySelector("#aria2-confirm-intercept");
  const toastEl = container.querySelector("#aria2-toast");

  const historyBarEl = container.querySelector("#aria2-history-bar");
  const historySearchEl = container.querySelector("#aria2-history-search");
  const historyStatusPillsEl = container.querySelector("#aria2-history-status-pills");
  const historyClearFailedBtn = container.querySelector("#aria2-history-clear-failed");
  const historyClearAllBtn = container.querySelector("#aria2-history-clear-all");

  const cfgToggleBtn = container.querySelector("#aria2-cfg-toggle-btn");
  const inlineCfgForm = container.querySelector("#aria2-inline-cfg");
  const inlineUrlInput = container.querySelector("#aria2-inline-url");
  const inlineSecretInput = container.querySelector("#aria2-inline-secret");
  const inlineDirInput = container.querySelector("#aria2-inline-dir");
  const inlinePickDirBtn = container.querySelector("#aria2-inline-pick-dir");
  const inlineSplitInput = container.querySelector("#aria2-inline-split");
  const secretToggleBtn = container.querySelector("#aria2-secret-toggle");
  const inlineTestBtn = container.querySelector("#aria2-inline-test");
  const inlineTestStatus = container.querySelector("#aria2-inline-test-status");
  const inlineSaveBtn = container.querySelector("#aria2-inline-save");
  const inlineCloseBtn = container.querySelector("#aria2-inline-close");
  const offlineCfgBtn = container.querySelector("#aria2-offline-cfg-btn");

  const modalEl = container.querySelector("#aria2-confirm-modal");
  const detailModalEl = container.querySelector("#aria2-detail-modal");
  for (const el of [modalEl, detailModalEl]) {
    if (el && el.parentElement !== document.body) {
      document.body.appendChild(el);
      ctx.onDispose(() => el.remove());
    }
  }

  const modalTitleEl = modalEl.querySelector("#aria2-modal-title");
  const modalQueueEl = modalEl.querySelector("#aria2-modal-queue");
  const modalAddBodyEl = modalEl.querySelector("#aria2-modal-add-body");
  const modalInterceptBodyEl = modalEl.querySelector("#aria2-modal-intercept-body");
  const modalUrisEl = modalEl.querySelector("#aria2-modal-uris");
  const modalUriCountEl = modalEl.querySelector("#aria2-modal-uri-count");
  const modalOutFieldEl = modalEl.querySelector("#aria2-modal-out-field");
  const modalOutInput = modalEl.querySelector("#aria2-modal-out");
  const modalDirInput = modalEl.querySelector("#aria2-modal-dir");
  const modalPickDirBtn = modalEl.querySelector("#aria2-modal-pick-dir");
  const modalDirChipsEl = modalEl.querySelector("#aria2-modal-dir-chips");
  const modalSplitInput = modalEl.querySelector("#aria2-modal-split");
  const modalLimitInput = modalEl.querySelector("#aria2-modal-limit");
  const modalAdvancedEl = modalEl.querySelector("#aria2-modal-advanced");
  const modalRefererInput = modalEl.querySelector("#aria2-modal-referer");
  const modalUaInput = modalEl.querySelector("#aria2-modal-ua");
  const modalCookieInput = modalEl.querySelector("#aria2-modal-cookie");
  const modalPauseCheck = modalEl.querySelector("#aria2-modal-pause");

  const interceptNameEl = modalEl.querySelector("#aria2-intercept-name");
  const interceptSizeEl = modalEl.querySelector("#aria2-intercept-size");
  const interceptDirEl = modalEl.querySelector("#aria2-intercept-dir");
  const interceptUriRowEl = modalEl.querySelector("#aria2-intercept-uri-row");
  const interceptUriEl = modalEl.querySelector("#aria2-intercept-uri");

  const modalKeepPausedBtn = modalEl.querySelector("#aria2-modal-keep-paused");
  const modalCancelBtn = modalEl.querySelector("#aria2-modal-cancel");
  const modalConfirmAllBtn = modalEl.querySelector("#aria2-modal-confirm-all");
  const modalConfirmBtn = modalEl.querySelector("#aria2-modal-confirm");
  const modalXBtn = modalEl.querySelector("#aria2-modal-x");

  const detailTitleEl = detailModalEl.querySelector("#aria2-detail-title");
  const detailBodyEl = detailModalEl.querySelector("#aria2-detail-body");
  const detailFootEl = detailModalEl.querySelector("#aria2-detail-foot");
  const detailXBtn = detailModalEl.querySelector("#aria2-detail-x");

  confirmInterceptEl.checked = ctx.storage.get(
    "intercept",
    localStorage.getItem("hub_aria2_confirm_intercept") === "1",
  );
  confirmInterceptEl.addEventListener("change", () => {
    ctx.storage.set("intercept", confirmInterceptEl.checked);
  });

  const cntAll = container.querySelector("#cnt-all");
  const cntActive = container.querySelector("#cnt-active");
  const cntWaiting = container.querySelector("#cnt-waiting");
  const cntComplete = container.querySelector("#cnt-complete");
  const cntError = container.querySelector("#cnt-error");
  const cntHistory = container.querySelector("#cnt-history");

  let baselineInitialized = false;
  const knownGids = new Set();
  const panelSubmittedGids = new Set();
  const pendingQueue = [];
  let activeModalItem = null;
  let refreshing = false;
  let pendingRefresh = false;
  let toastTimer = null;
  let clearConfirmArmed = false;
  let clearConfirmTimer = null;

  function showToast(text, isErr = false) {
    if (!toastEl || ctx.signal.aborted) return;
    toastEl.textContent = text;
    toastEl.className = `aria2-toast is-show${isErr ? " is-err" : ""}`;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      toastEl.classList.remove("is-show");
    }, 2400);
  }
  ctx.onDispose(() => {
    if (toastTimer) clearTimeout(toastTimer);
    if (clearConfirmTimer) clearTimeout(clearConfirmTimer);
  });

  function collectRecentDirs() {
    const dirs = [];
    const seen = new Set();
    const pushDir = (d) => {
      const clean = String(d || "").trim();
      if (!clean) return;
      const key = clean.replace(/\\/g, "/").toLowerCase();
      if (seen.has(key)) return;
      seen.add(key);
      dirs.push(clean);
    };
    pushDir(ctx.settings.get().dir);
    for (const d of ctx.storage.get("recentDirs", []) || []) pushDir(d);
    for (const h of state.history || []) pushDir(h.dir);
    for (const t of [...state.active, ...state.waiting, ...state.stopped]) pushDir(t.dir);
    return dirs.slice(0, 5);
  }

  function rememberDir(dir) {
    const clean = String(dir || "").trim();
    if (!clean) return;
    const prev = (ctx.storage.get("recentDirs", []) || []).filter(
      (d) => String(d).replace(/\\/g, "/").toLowerCase() !== clean.replace(/\\/g, "/").toLowerCase(),
    );
    ctx.storage.set("recentDirs", [clean, ...prev].slice(0, 6));
  }

  function renderModalDirChips() {
    const dirs = collectRecentDirs();
    if (!dirs.length) {
      modalDirChipsEl.innerHTML = "";
      return;
    }
    modalDirChipsEl.innerHTML = dirs
      .map(
        (d) =>
          `<button class="aria2-dir-chip" type="button" data-pick-chip="${escapeHtml(d)}" title="${escapeHtml(d)}">${escapeHtml(d)}</button>`,
      )
      .join("");
  }

  function updateModalUriStats() {
    const uris = parseUriLines(modalUrisEl.value);
    modalUriCountEl.textContent = uris.length ? `已识别 ${uris.length} 条链接` : "";
    const single = uris.length <= 1;
    modalOutFieldEl.style.display = single ? "" : "none";
    if (single && uris.length === 1) {
      const guess = inferFilenameFromUri(uris[0]);
      modalOutInput.placeholder = guess ? `留空默认：${guess}` : "留空自动使用远程文件名";
    } else {
      modalOutInput.placeholder = "留空自动使用远程文件名";
    }
    if (activeModalItem && activeModalItem.mode !== "intercept") {
      modalConfirmBtn.textContent = uris.length > 1 ? `批量添加 (${uris.length})` : "确认开始下载";
    }
  }

  function syncInlineInputs() {
    inlineUrlInput.value = ctx.settings.get().url || urlDefault;
    inlineSecretInput.value = "";
    inlineSecretInput.placeholder = ctx.settings.get().hasSecret ? "已配置，留空保留" : "未配置";
    inlineDirInput.value = ctx.settings.get().dir || "";
    inlineSplitInput.value = String(ctx.settings.get().split || 16);
  }

  function openInlineConfig() {
    syncInlineInputs();
    inlineTestStatus.classList.add("is-hidden");
    inlineCfgForm.classList.remove("is-hidden");
    inlineSecretInput.focus();
  }

  secretToggleBtn.addEventListener("click", () => {
    const isPwd = inlineSecretInput.type === "password";
    inlineSecretInput.type = isPwd ? "text" : "password";
    secretToggleBtn.textContent = isPwd ? "隐藏" : "显示";
  });

  inlinePickDirBtn.addEventListener("click", async () => {
    try {
      const picked = await ctx.call("pickDir", { initial_dir: inlineDirInput.value.trim() || null });
      if (picked) inlineDirInput.value = picked;
    } catch (err) {
      showToast(String(err?.message || err), true);
    }
  });

  inlineTestBtn.addEventListener("click", async () => {
    const url = inlineUrlInput.value.trim() || urlDefault;
    const secret = inlineSecretInput.value.trim();
    inlineTestBtn.disabled = true;
    inlineTestStatus.className = "inline-test-status";
    inlineTestStatus.textContent = "正在测试连接...";
    try {
      const ov = await ctx.call("test", { url, ...(secret ? { secret } : {}) });
      inlineTestStatus.className = "inline-test-status is-ok";
      inlineTestStatus.textContent = `连接成功：活跃 ${ov.stat.num_active} / 等待 ${ov.stat.num_waiting} / 已停 ${ov.stat.num_stopped}`;
    } catch (err) {
      inlineTestStatus.className = "inline-test-status is-err";
      inlineTestStatus.textContent = String(err?.message || err);
    } finally {
      inlineTestBtn.disabled = false;
    }
  });

  cfgToggleBtn.addEventListener("click", () => {
    const hidden = inlineCfgForm.classList.toggle("is-hidden");
    if (!hidden) {
      syncInlineInputs();
      inlineUrlInput.focus();
    }
  });
  inlineCloseBtn.addEventListener("click", () => inlineCfgForm.classList.add("is-hidden"));
  offlineCfgBtn.addEventListener("click", openInlineConfig);

  inlineCfgForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    inlineSaveBtn.disabled = true;
    const nextUrl = inlineUrlInput.value.trim() || urlDefault;
    const nextSecret = inlineSecretInput.value.trim();
    const nextDir = inlineDirInput.value.trim();
    const nextSplit = Math.max(1, Math.min(64, Number(inlineSplitInput.value) || 16));
    try {
      await ctx.settings.update({
        url: nextUrl,
        ...(nextSecret ? { secret: nextSecret } : {}),
        dir: nextDir,
        split: nextSplit,
      });
      await ctx.call("options");
      rememberDir(nextDir);
      inlineCfgForm.classList.add("is-hidden");
      showToast("aria2 配置已保存并应用");
    } catch (err) {
      state.error = String(err?.message || err);
      render();
    } finally {
      inlineSaveBtn.disabled = false;
    }
  });

  syncInlineInputs();
  ctx.settings.onChange(syncInlineInputs);

  function showNextModal() {
    if (ctx.signal.aborted || activeModalItem || !pendingQueue.length) return;
    activeModalItem = pendingQueue.shift();
    const remaining = pendingQueue.length;
    if (remaining > 0) {
      modalQueueEl.textContent = `队列剩余 +${remaining}`;
      modalQueueEl.classList.remove("is-hidden");
    } else {
      modalQueueEl.classList.add("is-hidden");
    }

    if (activeModalItem.mode === "intercept") {
      const t = activeModalItem.task;
      modalTitleEl.textContent = "拦截到新下载任务";
      modalAddBodyEl.style.display = "none";
      modalInterceptBodyEl.classList.remove("is-hidden");
      modalInterceptBodyEl.style.display = "flex";
      interceptNameEl.textContent = t.name || t.gid;
      interceptSizeEl.textContent = t.total_length > 0 ? formatBytes(t.total_length) : "未知大小（开始后获取）";
      interceptDirEl.textContent = t.dir || ctx.settings.get().dir || "aria2 默认目录";
      if (t.uri) {
        interceptUriRowEl.style.display = "grid";
        interceptUriEl.textContent = t.uri;
      } else {
        interceptUriRowEl.style.display = "none";
      }
      modalKeepPausedBtn.classList.remove("is-hidden");
      modalCancelBtn.textContent = "取消并删除";
      modalConfirmBtn.textContent = "确认继续下载";
      const interceptRest = pendingQueue.filter((q) => q.mode === "intercept").length;
      modalConfirmAllBtn.classList.toggle("is-hidden", interceptRest === 0);
      modalConfirmAllBtn.textContent = `全部确认 (${interceptRest + 1})`;
      ctx.workspace.focus();
    } else {
      modalTitleEl.textContent = activeModalItem.title || "新建下载任务";
      modalInterceptBodyEl.classList.add("is-hidden");
      modalInterceptBodyEl.style.display = "none";
      modalAddBodyEl.style.display = "flex";
      modalUrisEl.value = activeModalItem.uri || "";
      modalOutInput.value = activeModalItem.out || "";
      modalDirInput.value = activeModalItem.dir ?? (ctx.settings.get().dir || "");
      modalSplitInput.value = String(activeModalItem.split || ctx.settings.get().split || 16);
      modalLimitInput.value = "";
      modalRefererInput.value = "";
      modalUaInput.value = "";
      modalCookieInput.value = "";
      modalPauseCheck.checked = false;
      modalAdvancedEl.open = false;
      modalKeepPausedBtn.classList.add("is-hidden");
      modalConfirmAllBtn.classList.add("is-hidden");
      modalCancelBtn.textContent = "取消";
      renderModalDirChips();
      updateModalUriStats();
    }

    modalEl.classList.remove("is-hidden");
    if (activeModalItem.mode !== "intercept") {
      requestAnimationFrame(() => modalUrisEl.focus());
    }
  }

  function closeModal() {
    activeModalItem = null;
    modalEl.classList.add("is-hidden");
    showNextModal();
  }

  function openNewDownloadModal(prefill = {}) {
    pendingQueue.unshift({
      mode: "new",
      title: prefill.title || "新建下载任务",
      uri: prefill.uri || "",
      dir: prefill.dir,
      out: prefill.out || "",
      split: prefill.split,
      clearQuickInput: Boolean(prefill.clearQuickInput),
    });
    if (!activeModalItem) {
      showNextModal();
    }
  }

  modalUrisEl.addEventListener("input", updateModalUriStats);
  modalDirChipsEl.addEventListener("click", (e) => {
    const chip = e.target.closest("button[data-pick-chip]");
    if (!chip) return;
    modalDirInput.value = chip.dataset.pickChip;
  });

  modalPickDirBtn.addEventListener("click", async () => {
    try {
      const picked = await ctx.call("pickDir", {
        initial_dir: modalDirInput.value.trim() || ctx.settings.get().dir || null,
      });
      if (picked) modalDirInput.value = picked;
    } catch (err) {
      showToast(String(err?.message || err), true);
    }
  });

  modalXBtn.addEventListener("click", () => {
    if (activeModalItem?.mode === "intercept") {
      // Closing intercept dialog with X keeps the task paused safely instead of deleting it.
      closeModal();
    } else {
      modalCancelBtn.click();
    }
  });

  modalEl.addEventListener("click", (e) => {
    if (e.target === modalEl && activeModalItem?.mode !== "intercept") {
      closeModal();
    }
  });

  modalKeepPausedBtn.addEventListener("click", () => {
    showToast("已保留该任务为暂停状态");
    closeModal();
  });

  modalCancelBtn.addEventListener("click", async () => {
    const item = activeModalItem;
    closeModal();
    if (!item || item.mode !== "intercept") return;
    try {
      await ctx.call("control", { action: "remove", gid: item.task.gid });
      showToast(`已取消并删除：${item.task.name}`);
      await refresh();
    } catch (err) {
      state.error = String(err?.message || err);
      render();
    }
  });

  modalConfirmAllBtn.addEventListener("click", async () => {
    const items = [];
    if (activeModalItem?.mode === "intercept") items.push(activeModalItem);
    for (let i = pendingQueue.length - 1; i >= 0; i--) {
      if (pendingQueue[i].mode === "intercept") {
        items.push(pendingQueue.splice(i, 1)[0]);
      }
    }
    closeModal();
    try {
      for (const item of items) {
        await ctx.call("control", { action: "unpause", gid: item.task.gid });
      }
      showToast(`已确认继续 ${items.length} 个下载任务`);
      await refresh();
    } catch (err) {
      state.error = String(err?.message || err);
      render();
    }
  });

  modalConfirmBtn.addEventListener("click", async () => {
    const item = activeModalItem;
    if (!item) return;

    if (item.mode === "intercept") {
      closeModal();
      try {
        await ctx.call("control", { action: "unpause", gid: item.task.gid });
        showToast(`已开始下载：${item.task.name}`);
        await refresh();
      } catch (err) {
        state.error = String(err?.message || err);
        render();
      }
      return;
    }

    const uris = parseUriLines(modalUrisEl.value);
    if (!uris.length) {
      showToast("请至少输入一条下载链接", true);
      modalUrisEl.focus();
      return;
    }

    const dir = modalDirInput.value.trim() || null;
    const split = Math.max(1, Math.min(64, Number(modalSplitInput.value) || 16));
    const out = uris.length === 1 ? modalOutInput.value.trim() || null : null;
    const max_download_limit = modalLimitInput.value.trim() || null;
    const pause = modalPauseCheck.checked;
    const headers = [];
    if (modalRefererInput.value.trim()) headers.push(`Referer: ${modalRefererInput.value.trim()}`);
    if (modalUaInput.value.trim()) headers.push(`User-Agent: ${modalUaInput.value.trim()}`);
    if (modalCookieInput.value.trim()) headers.push(`Cookie: ${modalCookieInput.value.trim()}`);

    modalConfirmBtn.disabled = true;
    try {
      let okCount = 0;
      for (const uri of uris) {
        const gid = await ctx.call("addUri", {
          uri,
          dir,
          split,
          ...(out ? { out } : {}),
          ...(max_download_limit ? { max_download_limit } : {}),
          ...(headers.length ? { headers } : {}),
          ...(pause ? { pause: true } : {}),
        });
        if (gid) {
          knownGids.add(gid);
          panelSubmittedGids.add(gid);
        }
        okCount += 1;
      }
      if (dir) rememberDir(dir);
      if (item.clearQuickInput) uriInput.value = "";
      closeModal();
      showToast(okCount > 1 ? `已添加 ${okCount} 个下载任务` : "下载任务已添加");
      await refresh();
    } catch (err) {
      state.error = String(err?.message || err);
      showToast(String(err?.message || err), true);
      render();
    } finally {
      modalConfirmBtn.disabled = false;
    }
  });

  function openDetailModal(item, isHistory = false) {
    const meta = statusMeta(item.status);
    detailTitleEl.textContent = isHistory ? "历史记录详情" : "下载任务详情";
    const rows = [
      ["文件名", item.name || item.gid],
      ["状态", meta.label],
      ["GID", item.gid],
      [
        "大小 / 进度",
        `${formatBytes(item.completed_length)} / ${formatBytes(item.total_length)}${
          item.progress_pct != null ? ` (${Number(item.progress_pct).toFixed(1)}%)` : ""
        }`,
      ],
      ...(item.download_speed ? [["下载速度", formatSpeed(item.download_speed)]] : []),
      ...(item.recorded_at ? [["记录时间", formatFullDateTime(item.recorded_at)]] : []),
      ["保存路径", item.file_path || item.dir || "默认目录"],
      ...(item.uri ? [["来源链接", item.uri]] : []),
      ...(item.error_message ? [["错误信息", item.error_message]] : []),
    ];
    detailBodyEl.innerHTML = rows
      .map(
        ([k, v]) => `
        <div class="aria2-intercept-row">
          <span class="aria2-intercept-label">${escapeHtml(k)}</span>
          <span class="aria2-intercept-val">${escapeHtml(v)}</span>
        </div>
      `,
      )
      .join("");

    const targetPath = item.file_path || item.dir || "";
    const canOpen = isHistory ? Boolean(item.file_exists && targetPath) : item.status === "complete" && Boolean(targetPath);
    detailFootEl.innerHTML = `
      ${item.uri ? `<button class="btn btn-sm" type="button" data-detail-copy="${escapeHtml(item.uri)}">复制链接</button>` : ""}
      ${targetPath ? `<button class="btn btn-sm" type="button" data-detail-copy="${escapeHtml(targetPath)}">复制路径</button>` : ""}
      ${targetPath ? `<button class="btn btn-sm" type="button" data-detail-reveal="${escapeHtml(targetPath)}">在文件夹显示</button>` : ""}
      ${canOpen ? `<button class="btn btn-sm btn-primary" type="button" data-detail-open="${escapeHtml(targetPath)}">打开文件</button>` : ""}
      ${item.uri ? `<button class="btn btn-sm btn-primary" type="button" data-detail-redownload="${escapeHtml(item.uri)}" data-detail-dir="${escapeHtml(item.dir || "")}">重新下载</button>` : ""}
      <button class="btn btn-sm" type="button" id="aria2-detail-close">关闭</button>
    `;
    detailModalEl.classList.remove("is-hidden");
  }

  function closeDetailModal() {
    detailModalEl.classList.add("is-hidden");
  }

  detailXBtn.addEventListener("click", closeDetailModal);
  detailModalEl.addEventListener("click", (e) => {
    if (e.target === detailModalEl || e.target.id === "aria2-detail-close") {
      closeDetailModal();
      return;
    }
    const copyBtn = e.target.closest("button[data-detail-copy]");
    if (copyBtn) {
      ctx.copy(copyBtn.dataset.detailCopy).then(() => showToast("已复制到剪贴板")).catch((err) => showToast(String(err), true));
      return;
    }
    const revealBtn = e.target.closest("button[data-detail-reveal]");
    if (revealBtn) {
      ctx.call("reveal", { path: revealBtn.dataset.detailReveal }).catch((err) => showToast(String(err?.message || err), true));
      return;
    }
    const openBtn = e.target.closest("button[data-detail-open]");
    if (openBtn) {
      ctx.call("open", { path: openBtn.dataset.detailOpen }).catch((err) => showToast(String(err?.message || err), true));
      return;
    }
    const redlBtn = e.target.closest("button[data-detail-redownload]");
    if (redlBtn) {
      closeDetailModal();
      openNewDownloadModal({
        title: "重新下载",
        uri: redlBtn.dataset.detailRedownload,
        dir: redlBtn.dataset.detailDir,
      });
    }
  });

  ctx.listen(document, "keydown", (e) => {
    if (e.key === "Escape") {
      if (!detailModalEl.classList.contains("is-hidden")) {
        closeDetailModal();
        return;
      }
      if (!modalEl.classList.contains("is-hidden")) {
        modalXBtn.click();
      }
    } else if ((e.ctrlKey || e.metaKey) && e.key === "Enter" && !modalEl.classList.contains("is-hidden")) {
      e.preventDefault();
      modalConfirmBtn.click();
    }
  });

  function splitStopped() {
    const stopped = state.stopped || [];
    const complete = stopped.filter((t) => t.status === "complete");
    const error = stopped.filter((t) => t.status !== "complete");
    return { complete, error };
  }

  function getFilteredTasks() {
    const { active, waiting, filter } = state;
    const { complete, error } = splitStopped();
    if (filter === "active") return active;
    if (filter === "waiting") return waiting;
    if (filter === "complete") return complete;
    if (filter === "error") return error;
    return [...active, ...waiting, ...complete, ...error];
  }

  function getFilteredHistory() {
    const q = state.historyQuery.trim().toLowerCase();
    const st = state.historyStatus;
    return (state.history || []).filter((h) => {
      if (st !== "all" && h.status !== st) return false;
      if (!q) return true;
      return [h.name, h.dir, h.uri, h.error_message].join(" ").toLowerCase().includes(q);
    });
  }

  function renderHistoryList() {
    const items = getFilteredHistory();
    if (!items.length) {
      taskListEl.innerHTML = `<div class="empty-state">${
        state.history.length ? "没有匹配的下载历史记录" : "暂无持久化下载历史，任务完成或出错后将自动保存"
      }</div>`;
      return;
    }

    taskListEl.innerHTML = items
      .map((h) => {
        const meta = statusMeta(h.status);
        const isComplete = h.status === "complete";
        const targetPath = h.file_path || h.dir || "";
        const timeText = formatRelativeTime(h.recorded_at);
        const fullTime = formatFullDateTime(h.recorded_at);
        const missingBadge =
          isComplete && h.file_path && !h.file_exists
            ? `<span class="aria2-missing-badge" title="原路径未找到文件">文件已移动/删除</span>`
            : "";

        return `
          <div class="task-row" data-history-gid="${escapeHtml(h.gid)}">
            <div class="task-main">
              <div class="task-title-line">
                <span class="aria2-status-tag ${meta.cls}">${escapeHtml(meta.label)}</span>
                <span class="task-name" data-detail-history="${escapeHtml(h.gid)}" title="${escapeHtml(h.name)}">${escapeHtml(h.name)}</span>
                ${missingBadge}
              </div>
              <div class="task-stats">
                <span>${formatBytes(h.total_length || h.completed_length)}</span>
                <span title="${escapeHtml(fullTime)}">${escapeHtml(timeText)}</span>
                ${h.dir ? `<span class="task-stat-dir" title="${escapeHtml(h.dir)}">${escapeHtml(h.dir)}</span>` : ""}
                ${h.error_message ? `<span class="task-stat-err">${escapeHtml(h.error_message)}</span>` : ""}
              </div>
            </div>
            <div class="task-actions">
              ${isComplete && h.file_exists && targetPath ? `<button class="btn btn-sm btn-primary" data-open-file="${escapeHtml(targetPath)}">打开</button>` : ""}
              ${targetPath ? `<button class="btn btn-sm" data-reveal-file="${escapeHtml(targetPath)}">在文件夹显示</button>` : ""}
              ${h.uri ? `<button class="btn btn-sm" data-redownload-uri="${escapeHtml(h.uri)}" data-redownload-dir="${escapeHtml(h.dir || "")}">重新下载</button>` : ""}
              ${h.uri ? `<button class="btn btn-sm" data-copy-uri="${escapeHtml(h.uri)}">复制链接</button>` : ""}
              <button class="btn btn-sm btn-danger" data-delete-history="${escapeHtml(h.gid)}">删除</button>
            </div>
          </div>
        `;
      })
      .join("");
  }

  function render() {
    const { online, error, stat, active, waiting, filter } = state;
    const { complete, error: errorTasks } = splitStopped();

    statusBadge.className = `status-badge ${online ? "is-online" : error ? "is-offline" : ""}`;
    statusBadge.innerHTML = `<span class="status-dot"></span>${online ? "在线" : error ? "离线" : "待机"}`;

    globalStatEl.textContent = `↓ ${formatSpeed(stat.download_speed)} · ↑ ${formatSpeed(stat.upload_speed)}`;

    if (error) {
      offlineBanner.classList.remove("is-hidden");
      offlineMsg.textContent = `aria2 离线: ${error}`;
    } else {
      offlineBanner.classList.add("is-hidden");
    }

    cntActive.textContent = String(active.length);
    cntWaiting.textContent = String(waiting.length);
    cntComplete.textContent = String(complete.length);
    cntError.textContent = String(errorTasks.length);
    cntAll.textContent = String(active.length + waiting.length + complete.length + errorTasks.length);
    cntHistory.textContent = String((state.history || []).length);

    const isHistoryTab = filter === "history";
    historyBarEl.classList.toggle("is-hidden", !isHistoryTab);

    if (isHistoryTab) {
      renderHistoryList();
      return;
    }

    const tasks = getFilteredTasks();
    if (!tasks.length) {
      taskListEl.innerHTML = `<div class="empty-state">当前分类暂无下载任务</div>`;
      return;
    }

    taskListEl.innerHTML = tasks
      .map((t) => {
        const meta = statusMeta(t.status);
        const isComplete = t.status === "complete";
        const isErr = t.status === "error" || t.status === "removed";
        const isPausedOrWaiting = t.status === "paused" || t.status === "waiting";
        const pct = Number(t.progress_pct || 0).toFixed(1);
        const fillCls = isErr
          ? "is-danger"
          : isComplete
            ? "is-success"
            : isPausedOrWaiting
              ? "is-warn"
              : "";
        const targetPath = t.file_path || t.dir || "";
        const eta = t.status === "active" ? formatEta(t.total_length, t.completed_length, t.download_speed) : "";

        let actionBtns = "";
        if (isComplete) {
          actionBtns = `
            ${targetPath ? `<button class="btn btn-sm btn-primary" data-open-file="${escapeHtml(targetPath)}">打开</button>` : ""}
            ${targetPath ? `<button class="btn btn-sm" data-reveal-file="${escapeHtml(targetPath)}">在文件夹显示</button>` : ""}
            ${t.uri ? `<button class="btn btn-sm" data-copy-uri="${escapeHtml(t.uri)}">复制链接</button>` : ""}
            <button class="btn btn-sm btn-danger" data-action="removeDownloadResult" data-gid="${escapeHtml(t.gid)}">清理</button>
          `;
        } else if (isErr) {
          actionBtns = `
            ${t.uri ? `<button class="btn btn-sm btn-primary" data-redownload-uri="${escapeHtml(t.uri)}" data-redownload-dir="${escapeHtml(t.dir || "")}">重试</button>` : ""}
            ${t.uri ? `<button class="btn btn-sm" data-copy-uri="${escapeHtml(t.uri)}">复制链接</button>` : ""}
            <button class="btn btn-sm btn-danger" data-action="removeDownloadResult" data-gid="${escapeHtml(t.gid)}">清理</button>
          `;
        } else {
          actionBtns = `
            ${
              t.status === "active"
                ? `<button class="btn btn-sm" data-action="pause" data-gid="${escapeHtml(t.gid)}">暂停</button>`
                : `<button class="btn btn-sm btn-primary" data-action="unpause" data-gid="${escapeHtml(t.gid)}">继续</button>`
            }
            ${t.uri ? `<button class="btn btn-sm" data-copy-uri="${escapeHtml(t.uri)}">复制链接</button>` : ""}
            <button class="btn btn-sm btn-danger" data-action="remove" data-gid="${escapeHtml(t.gid)}">删除</button>
          `;
        }

        return `
          <div class="task-row">
            <div class="task-main">
              <div class="task-title-line">
                <span class="aria2-status-tag ${meta.cls}">${escapeHtml(meta.label)}</span>
                <span class="task-name" data-detail-task="${escapeHtml(t.gid)}" title="${escapeHtml(t.name)}">${escapeHtml(t.name)}</span>
              </div>
              <div class="progress-track">
                <div class="progress-fill ${fillCls}" style="width:${Math.max(0, Math.min(100, Number(pct)))}%"></div>
              </div>
              <div class="task-stats">
                <span>${pct}%</span>
                <span>${formatBytes(t.completed_length)} / ${formatBytes(t.total_length)}</span>
                ${t.status === "active" ? `<span>↓ ${formatSpeed(t.download_speed)}</span>` : ""}
                ${t.upload_speed > 0 ? `<span>↑ ${formatSpeed(t.upload_speed)}</span>` : ""}
                ${eta ? `<span>剩余 ${eta}</span>` : ""}
                ${t.status === "active" ? `<span>连接 ${t.connections}</span>` : ""}
                ${t.dir ? `<span class="task-stat-dir" title="${escapeHtml(t.dir)}">${escapeHtml(t.dir)}</span>` : ""}
                ${t.error_message ? `<span class="task-stat-err">${escapeHtml(t.error_message)}</span>` : ""}
              </div>
            </div>
            <div class="task-actions">${actionBtns}</div>
          </div>
        `;
      })
      .join("");
  }

  async function refreshHistory() {
    if (ctx.signal.aborted) return;
    try {
      const items = await ctx.call("history");
      if (Array.isArray(items)) {
        state.history = items;
      }
    } catch {
      // Keep previous history snapshot if unavailable
    }
  }

  async function refresh() {
    if (ctx.signal.aborted) return;
    if (refreshing) {
      pendingRefresh = true;
      return;
    }
    refreshing = true;
    try {
      const overview = await ctx.call("overview");
      state.online = true;
      state.error = "";
      state.stat = overview.stat;
      state.active = overview.active || [];
      state.waiting = overview.waiting || [];
      state.stopped = overview.stopped || [];

      const liveList = [...state.active, ...state.waiting];
      if (!baselineInitialized) {
        for (const t of [...liveList, ...state.stopped]) {
          knownGids.add(t.gid);
        }
        baselineInitialized = true;
      } else if (confirmInterceptEl.checked) {
        for (const t of liveList) {
          if (!knownGids.has(t.gid) && !panelSubmittedGids.has(t.gid)) {
            knownGids.add(t.gid);
            if (t.status === "active" || t.status === "waiting") {
              await ctx.call("control", { action: "pause", gid: t.gid }).catch(() => {});
              pendingQueue.push({ mode: "intercept", task: t });
            }
          }
        }
        showNextModal();
      } else {
        for (const t of liveList) knownGids.add(t.gid);
      }
    } catch (err) {
      state.online = false;
      state.error = String(err?.message || err);
    } finally {
      await refreshHistory();
      refreshing = false;
    }
    render();
    if (ctx.signal.aborted) return;
    ctx.metric("aria2 ↓", state.online ? formatSpeed(state.stat.download_speed) : "离线");
    ctx.status(
      state.online ? "online" : "offline",
      state.online ? `${state.stat.num_active} 个下载中 · ${state.stat.num_waiting} 个等待中` : state.error,
    );
    ctx.changed();
    if (pendingRefresh) {
      pendingRefresh = false;
      await refresh();
    }
  }

  function handleAddUri() {
    const uri = uriInput.value.trim();
    if (!uri) {
      openNewDownloadModal();
      return;
    }
    if (confirmInterceptEl.checked) {
      openNewDownloadModal({
        title: "确认添加下载",
        uri,
        clearQuickInput: true,
      });
      return;
    }
    addBtn.disabled = true;
    ctx
      .call("addUri", { uri })
      .then((gid) => {
        if (gid) {
          knownGids.add(gid);
          panelSubmittedGids.add(gid);
        }
        uriInput.value = "";
        showToast("已添加下载任务");
        return refresh();
      })
      .catch((err) => {
        state.error = String(err?.message || err);
        render();
      })
      .finally(() => {
        addBtn.disabled = false;
      });
  }

  function switchFilter(nextFilter) {
    state.filter = nextFilter;
    for (const el of filterTabsEl.querySelectorAll(".tab-btn")) {
      el.classList.toggle("is-active", el.dataset.filter === nextFilter);
    }
    render();
  }

  newBtn.addEventListener("click", () => {
    openNewDownloadModal({ uri: uriInput.value.trim(), clearQuickInput: Boolean(uriInput.value.trim()) });
  });
  addBtn.addEventListener("click", handleAddUri);
  uriInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      handleAddUri();
    }
  });

  filterTabsEl.addEventListener("click", async (e) => {
    const btn = e.target.closest(".tab-btn");
    if (!btn) return;
    switchFilter(btn.dataset.filter);
    if (btn.dataset.filter === "history") {
      await refreshHistory();
      render();
    }
  });

  historySearchEl.addEventListener("input", () => {
    state.historyQuery = historySearchEl.value;
    render();
  });

  historyStatusPillsEl.addEventListener("click", (e) => {
    const pill = e.target.closest(".aria2-pill");
    if (!pill) return;
    state.historyStatus = pill.dataset.hstatus;
    for (const el of historyStatusPillsEl.querySelectorAll(".aria2-pill")) {
      el.classList.toggle("is-active", el === pill);
    }
    render();
  });

  historyClearFailedBtn.addEventListener("click", async () => {
    try {
      const removed = await ctx.call("clearHistory", { status: "failed" });
      await refreshHistory();
      render();
      showToast(removed ? `已清理 ${removed} 条失败/已移除历史` : "没有可清理的失败记录");
    } catch (err) {
      showToast(String(err?.message || err), true);
    }
  });

  historyClearAllBtn.addEventListener("click", async () => {
    if (!clearConfirmArmed) {
      clearConfirmArmed = true;
      historyClearAllBtn.textContent = "再次点击确认清空";
      clearConfirmTimer = setTimeout(() => {
        clearConfirmArmed = false;
        historyClearAllBtn.textContent = "清空历史";
      }, 3000);
      return;
    }
    clearConfirmArmed = false;
    if (clearConfirmTimer) clearTimeout(clearConfirmTimer);
    historyClearAllBtn.textContent = "清空历史";
    try {
      const removed = await ctx.call("clearHistory", {});
      await refreshHistory();
      render();
      showToast(`已清空 ${removed} 条下载历史`);
    } catch (err) {
      showToast(String(err?.message || err), true);
    }
  });

  taskListEl.addEventListener("click", async (e) => {
    const detailTaskEl = e.target.closest("[data-detail-task]");
    if (detailTaskEl) {
      const gid = detailTaskEl.dataset.detailTask;
      const task = [...state.active, ...state.waiting, ...state.stopped].find((t) => t.gid === gid);
      if (task) openDetailModal(task, false);
      return;
    }
    const detailHistEl = e.target.closest("[data-detail-history]");
    if (detailHistEl) {
      const gid = detailHistEl.dataset.detailHistory;
      const item = (state.history || []).find((h) => h.gid === gid);
      if (item) openDetailModal(item, true);
      return;
    }
    const copyBtn = e.target.closest("button[data-copy-uri]");
    if (copyBtn) {
      try {
        await ctx.copy(copyBtn.dataset.copyUri);
        showToast("已复制下载链接");
      } catch (err) {
        showToast(String(err?.message || err), true);
      }
      return;
    }
    const redlBtn = e.target.closest("button[data-redownload-uri]");
    if (redlBtn) {
      openNewDownloadModal({
        title: "重新下载",
        uri: redlBtn.dataset.redownloadUri,
        dir: redlBtn.dataset.redownloadDir,
      });
      return;
    }
    const delHistBtn = e.target.closest("button[data-delete-history]");
    if (delHistBtn) {
      delHistBtn.disabled = true;
      try {
        await ctx.call("deleteHistory", { gid: delHistBtn.dataset.deleteHistory });
        await refreshHistory();
        render();
        showToast("已删除该条历史记录");
      } catch (err) {
        showToast(String(err?.message || err), true);
      }
      return;
    }
    const openBtn = e.target.closest("button[data-open-file]");
    if (openBtn) {
      try {
        await ctx.call("open", { path: openBtn.dataset.openFile });
      } catch (err) {
        showToast(String(err?.message || err), true);
      }
      return;
    }
    const revealBtn = e.target.closest("button[data-reveal-file]");
    if (revealBtn) {
      try {
        await ctx.call("reveal", { path: revealBtn.dataset.revealFile });
      } catch (err) {
        showToast(String(err?.message || err), true);
      }
      return;
    }
    const btn = e.target.closest("button[data-action]");
    if (!btn) return;
    btn.disabled = true;
    try {
      await ctx.call("control", { action: btn.dataset.action, gid: btn.dataset.gid });
      await refresh();
    } catch (err) {
      state.error = String(err?.message || err);
      render();
    }
  });

  pauseAllBtn.addEventListener("click", async () => {
    try {
      await ctx.call("pauseAll");
      showToast("已暂停全部任务");
      await refresh();
    } catch (err) {
      state.error = String(err?.message || err);
      render();
    }
  });

  unpauseAllBtn.addEventListener("click", async () => {
    try {
      await ctx.call("unpauseAll");
      showToast("已恢复全部任务");
      await refresh();
    } catch (err) {
      state.error = String(err?.message || err);
      render();
    }
  });

  purgeBtn.addEventListener("click", async () => {
    try {
      await ctx.call("purgeDownloadResult");
      showToast("已清理 aria2 已停止任务（历史记录已保留）");
      await refresh();
    } catch (err) {
      state.error = String(err?.message || err);
      render();
    }
  });

  refreshBtn.addEventListener("click", refresh);
  retryBtn.addEventListener("click", refresh);
  ctx.onNative("aria2-event", () => refresh()).catch((e) => ctx.status("error", e.message));

  return {
    refresh,
    focus: () => uriInput.focus(),
    openNewModal: (prefill) => openNewDownloadModal(prefill),
    openHistory: async (query = "") => {
      state.historyQuery = query;
      historySearchEl.value = query;
      switchFilter("history");
      await refreshHistory();
      render();
    },
  };
}

import { api } from "../api.js";
import { escapeHtml as esc, formatBytes } from "../store.js";
import { formatShortDateTime } from "../ui-utils.js";
import { renderSafeMarkdown } from "./herdr-messages.js";

const CHANNEL_KEY = "astrism.updateChannel";

function readChannel() {
  try {
    const v = localStorage.getItem(CHANNEL_KEY);
    return v === "ci" ? "ci" : "release";
  } catch {
    return "release";
  }
}

function writeChannel(ch) {
  try {
    localStorage.setItem(CHANNEL_KEY, ch === "ci" ? "ci" : "release");
  } catch {}
}

export function initAppUpdater({ topbarBtn, settingsHost }) {
  let channel = readChannel();
  let checking = false;
  let installing = false;
  let lastResult = null;
  let lastError = "";
  let progress = null;

  const backdrop = document.createElement("div");
  backdrop.className = "upd-modal-backdrop is-hidden";
  backdrop.id = "hub-update-modal";
  backdrop.innerHTML = `
    <div class="upd-modal" role="dialog" aria-modal="true" aria-label="检查更新">
      <div class="upd-modal-head">
        <div class="upd-modal-title">
          <span>Astrism 更新</span>
          <div class="theme-segmented" data-upd-channel-group role="group" aria-label="更新通道">
            <button type="button" class="theme-seg-btn" data-upd-ch="release">Release</button>
            <button type="button" class="theme-seg-btn" data-upd-ch="ci">CI</button>
          </div>
        </div>
        <button type="button" class="dsh-modal-close" data-upd-close aria-label="关闭">×</button>
      </div>
      <div class="upd-modal-body" id="upd-modal-body"></div>
      <div class="upd-modal-foot" id="upd-modal-foot"></div>
    </div>
  `;
  document.body.appendChild(backdrop);

  const modalBody = backdrop.querySelector("#upd-modal-body");
  const modalFoot = backdrop.querySelector("#upd-modal-foot");

  function syncChannelButtons(root) {
    if (!root) return;
    for (const btn of root.querySelectorAll("[data-upd-ch]")) {
      const active = btn.dataset.updCh === channel;
      btn.classList.toggle("is-active", active);
      btn.setAttribute("aria-pressed", String(active));
    }
  }

  function renderTopbar() {
    if (!topbarBtn) return;
    const show = Boolean(lastResult?.has_update);
    topbarBtn.classList.toggle("is-hidden", !show);
    if (show) {
      const label = lastResult.tag_name || `v${lastResult.latest_version}`;
      const chBadge = lastResult.channel === "ci" ? "CI " : "";
      topbarBtn.innerHTML = `<span class="topbar-update-dot"></span><span>更新 ${esc(chBadge + label)}</span>`;
      topbarBtn.title = `发现新版本 ${label}（${lastResult.channel === "ci" ? "CI 通道" : "Release 通道"}），点击查看`;
    }
  }

  function renderSettings() {
    if (!settingsHost) return;
    let statusCls = "upd-settings-status";
    let statusText = `当前通道：${channel === "ci" ? "CI（预发布 / 构建）" : "Release（稳定版）"}`;
    if (checking) {
      statusText = `正在检查 ${channel === "ci" ? "CI" : "Release"} 通道更新...`;
    } else if (lastError) {
      statusCls += " is-error";
      statusText = lastError;
    } else if (lastResult) {
      if (lastResult.has_update) {
        statusCls += " is-ok";
        statusText = `发现新版本 ${lastResult.tag_name || lastResult.latest_version}（当前 ${lastResult.current_version}）`;
      } else if (!lastResult.tag_name) {
        statusText = lastResult.name || "暂无可用版本";
      } else {
        statusCls += " is-ok";
        statusText = `已是最新（${lastResult.tag_name || lastResult.current_version}）`;
      }
    }

    settingsHost.innerHTML = `
      <div class="upd-settings-box">
        <div class="upd-settings-top">
          <div>
            <div class="dsh-row-title">应用更新通道</div>
            <div class="dsh-row-desc">Release 为正式发行版，CI 为预发布与最新构建通道</div>
          </div>
          <div style="display:flex;gap:8px;align-items:center;flex-wrap:wrap;">
            <div class="theme-segmented" data-upd-channel-group role="group" aria-label="更新通道">
              <button type="button" class="theme-seg-btn" data-upd-ch="release">Release</button>
              <button type="button" class="theme-seg-btn" data-upd-ch="ci">CI</button>
            </div>
            <button type="button" class="btn btn-sm" data-upd-check ${checking || installing ? "disabled" : ""}>${checking ? "检查中..." : "检查更新"}</button>
            ${
              lastResult?.has_update
                ? `<button type="button" class="btn btn-sm btn-primary" data-upd-open-modal>查看并更新</button>`
                : ""
            }
          </div>
        </div>
        <div class="${statusCls}">${esc(statusText)}</div>
      </div>
    `;
    syncChannelButtons(settingsHost);
    settingsHost.querySelector("[data-upd-check]")?.addEventListener("click", () => check({ openModalOnUpdate: true }));
    settingsHost.querySelector("[data-upd-open-modal]")?.addEventListener("click", openModal);
    for (const btn of settingsHost.querySelectorAll("[data-upd-ch]")) {
      btn.addEventListener("click", () => setChannel(btn.dataset.updCh, true));
    }
  }

  function renderModal() {
    syncChannelButtons(backdrop);
    if (checking && !lastResult) {
      modalBody.innerHTML = `<div style="padding:18px 0;color:var(--ink-soft);font-size:13px;">正在从 GitHub 查询 ${channel === "ci" ? "CI" : "Release"} 通道最新版本...</div>`;
      modalFoot.innerHTML = `<button type="button" class="btn btn-sm" data-upd-close>关闭</button>`;
      return;
    }

    const r = lastResult;
    const errHtml = lastError ? `<div class="upd-error-box">${esc(lastError)}</div>` : "";
    const progressHtml = progress
      ? `
        <div class="upd-progress-wrap">
          <div class="upd-progress-top">
            <span>${esc(progress.message || "处理中...")}</span>
            <span>${
              progress.total > 0
                ? `${Number(progress.percent || 0).toFixed(0)}% · ${formatBytes(progress.downloaded)} / ${formatBytes(progress.total)}`
                : progress.downloaded > 0
                  ? formatBytes(progress.downloaded)
                  : ""
            }</span>
          </div>
          <div class="upd-progress-track">
            <div class="upd-progress-fill" style="width:${Math.max(2, Math.min(100, Number(progress.percent || 0)))}%"></div>
          </div>
        </div>`
      : "";

    if (!r) {
      modalBody.innerHTML = `${errHtml}<div style="color:var(--ink-muted);font-size:12.5px;">点击下方「重新检查」查询最新版本。</div>`;
      modalFoot.innerHTML = `
        <button type="button" class="btn btn-sm" data-upd-recheck ${checking ? "disabled" : ""}>重新检查</button>
        <button type="button" class="btn btn-sm" data-upd-close>关闭</button>
      `;
      return;
    }

    const hasAsset = Boolean(r.asset?.download_url);
    const kindText =
      r.asset?.install_kind === "portable_exe"
        ? "替换二进制并重启"
        : r.asset?.install_kind === "zip"
          ? "解压替换并重启"
          : r.asset?.install_kind === "installer"
            ? "下载并运行安装程序"
            : "前往 GitHub 下载";

    modalBody.innerHTML = `
      ${errHtml}
      <div class="upd-version-banner">
        <div class="upd-version-pair">
          <span>v${esc(r.current_version)}</span>
          <span class="upd-version-arrow">→</span>
          <span>${esc(r.tag_name || (r.latest_version ? `v${r.latest_version}` : "无新版本"))}</span>
          ${r.channel === "ci" ? `<span class="tag">CI</span>` : `<span class="tag">Release</span>`}
          ${r.prerelease ? `<span class="tag">Pre-release</span>` : ""}
        </div>
        <span class="tag">${r.has_update ? "可更新" : "已是最新"}</span>
      </div>
      <div class="upd-meta-row">
        ${r.name ? `<span>${esc(r.name)}</span>` : ""}
        ${r.published_at ? `<span>· 发布于 ${esc(formatShortDateTime(r.published_at))}</span>` : ""}
        ${r.asset ? `<span>· 安装包 ${esc(r.asset.name)} (${formatBytes(r.asset.size)})</span>` : ""}
      </div>
      <div class="upd-notes">
        ${r.body ? renderSafeMarkdown(r.body) : `<span style="color:var(--ink-muted);">该版本未附带更新说明。</span>`}
      </div>
      ${progressHtml}
    `;

    modalFoot.innerHTML = `
      <div style="display:flex;gap:8px;flex-wrap:wrap;">
        <button type="button" class="btn btn-sm" data-upd-recheck ${checking || installing ? "disabled" : ""}>${checking ? "检查中..." : "重新检查"}</button>
        ${r.html_url ? `<button type="button" class="btn btn-sm" data-upd-open-url>在浏览器打开</button>` : ""}
      </div>
      <div style="display:flex;gap:8px;flex-wrap:wrap;">
        <button type="button" class="btn btn-sm" data-upd-close ${installing ? "disabled" : ""}>稍后</button>
        ${
          r.has_update && hasAsset
            ? `<button type="button" class="btn btn-sm btn-primary" data-upd-install ${installing ? "disabled" : ""}>${installing ? "正在更新..." : `立即更新（${kindText}）`}</button>`
            : ""
        }
      </div>
    `;
  }

  function renderAll() {
    renderTopbar();
    renderSettings();
    if (!backdrop.classList.contains("is-hidden")) {
      renderModal();
    }
  }

  function openModal() {
    backdrop.classList.remove("is-hidden");
    renderModal();
  }

  function closeModal() {
    if (installing) return;
    backdrop.classList.add("is-hidden");
  }

  async function setChannel(next, triggerCheck = false) {
    const normalized = next === "ci" ? "ci" : "release";
    if (normalized === channel && !triggerCheck) return;
    channel = normalized;
    writeChannel(channel);
    lastResult = null;
    lastError = "";
    progress = null;
    renderAll();
    if (triggerCheck) {
      await check({ openModalOnUpdate: false });
    }
  }

  async function check({ silent = false, openModalOnUpdate = false } = {}) {
    if (checking) return lastResult;
    checking = true;
    lastError = "";
    if (!silent) renderAll();
    try {
      lastResult = await api.checkUpdate(channel);
      if (openModalOnUpdate && !silent) openModal();
    } catch (e) {
      if (!silent) lastError = String(e?.message || e);
    } finally {
      checking = false;
      renderAll();
    }
    return lastResult;
  }

  async function install() {
    if (installing || !lastResult?.asset) return;
    installing = true;
    lastError = "";
    progress = { stage: "downloading", downloaded: 0, total: lastResult.asset.size || 0, percent: 0, message: "正在准备下载..." };
    renderModal();
    try {
      await api.installUpdate({
        downloadUrl: lastResult.asset.download_url,
        assetName: lastResult.asset.name,
        installKind: lastResult.asset.install_kind,
        expectedSize: lastResult.asset.size || null,
      });
    } catch (e) {
      installing = false;
      lastError = String(e?.message || e);
      progress = null;
      renderAll();
    }
  }

  backdrop.addEventListener("click", (e) => {
    if (e.target === backdrop || e.target.closest("[data-upd-close]")) {
      closeModal();
      return;
    }
    const chBtn = e.target.closest("[data-upd-ch]");
    if (chBtn && !installing) {
      void setChannel(chBtn.dataset.updCh, true);
      return;
    }
    if (e.target.closest("[data-upd-recheck]")) {
      void check({ openModalOnUpdate: false });
      return;
    }
    if (e.target.closest("[data-upd-open-url]") && lastResult?.html_url) {
      void api.openReleaseUrl(lastResult.html_url);
      return;
    }
    if (e.target.closest("[data-upd-install]")) {
      void install();
    }
  });

  topbarBtn?.addEventListener("click", openModal);

  void api
    .listen("hub-update-progress", ({ payload }) => {
      if (!payload) return;
      progress = payload;
      if (payload.stage === "error") {
        installing = false;
        lastError = payload.message || "更新失败";
      }
      renderModal();
    })
    .catch(() => {});

  renderAll();
  // Silent startup check after 4s so initial render stays instant.
  setTimeout(() => void check({ silent: true }), 4000);

  return { check, openModal, setChannel };
}

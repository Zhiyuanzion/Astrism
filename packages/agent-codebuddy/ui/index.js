import { showConfirmDialog } from "astrism/scripts/ui-utils.js";

const SIX_HOURS_MS = 6 * 60 * 60 * 1000;

function esc(value) {
  return String(value ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function shortUid(uid) {
  const s = String(uid || "").trim();
  if (s.length <= 10) return s;
  return `${s.slice(0, 4)}…${s.slice(-6)}`;
}

function formatExpiry(expiresAt, expired) {
  if (!expiresAt) return "";
  if (expired) return "凭证已过期";
  const diffDays = Math.floor((expiresAt - Date.now()) / 86_400_000);
  if (diffDays <= 0) return "24 小时内过期";
  return `剩余 ${diffDays} 天有效`;
}

export function activate(ctx) {
  const runAutoCheckin = () => {
    const s = ctx.settings.get();
    if (s.auto_checkin === false) return;
    ctx.call("checkin", { auto: true }).catch(() => {});
  };

  const startupTimer = setTimeout(runAutoCheckin, 3000);
  ctx.interval(runAutoCheckin, SIX_HOURS_MS);

  return {
    dispose() {
      clearTimeout(startupTimer);
    },
    mountSettings(root) {
      root.innerHTML = `
        <div class="cb-panel">
          <section class="cb-card">
            <div class="cb-card-head">
              <div>
                <h4 class="cb-title">每日签到</h4>
                <p class="cb-sub" data-current-summary>正在读取本机 CodeBuddy 登录状态…</p>
              </div>
              <span class="cb-badge" data-current-badge>检测中</span>
            </div>
            <div class="cb-actions">
              <button type="button" class="btn btn-sm btn-primary" data-act="checkin">立即签到</button>
              <button type="button" class="btn btn-sm" data-act="checkin-all">全部账号签到</button>
              <button type="button" class="btn btn-sm" data-act="refresh">刷新状态</button>
            </div>
            <label class="cb-toggle">
              <input type="checkbox" data-auto-checkin />
              <span>启动时自动每日签到（每日仅签一次）</span>
            </label>
            <div class="cb-status" role="status" data-checkin-status></div>
          </section>

          <section class="cb-card">
            <div class="cb-card-head">
              <div>
                <h4 class="cb-title">多账号管理与轮换</h4>
                <p class="cb-sub">在终端运行 <code>codebuddy</code> 登录其他账号后，点「保存当前账号」即可加入轮换列表。</p>
              </div>
              <button type="button" class="btn btn-sm" data-act="rotate">轮换到下一个</button>
            </div>
            <div class="cb-save-row">
              <input class="input" type="text" data-label-input placeholder="可选备注（如：主号 / 备用号）" autocomplete="off" />
              <button type="button" class="btn btn-sm btn-primary" data-act="save">保存当前账号</button>
            </div>
            <div class="cb-account-list" data-account-list></div>
          </section>

          <form class="plugin-form cb-card" data-cli-form autocomplete="off">
            <h4 class="cb-title">CLI 基础设置</h4>
            <div>
              <label class="cb-toggle">
                <input type="checkbox" name="astrism_prompt" aria-describedby="cb-prompt-hint" />
                <span>使用 Astrism 精简提示词</span>
              </label>
              <p class="cb-sub" id="cb-prompt-hint">替换 CodeBuddy 官方主提示词，保留原生工具说明和审批规则。取消勾选可恢复官方主提示词。仅影响面板对话。</p>
            </div>
            <div class="plugin-field">
              <label for="cb-permission-mode">默认权限模式</label>
              <input id="cb-permission-mode" class="input" name="permission_mode"
                placeholder="可选：default / acceptEdits / auto / plan / dontAsk / bypassPermissions / fullAccess" />
            </div>
            <div class="plugin-field">
              <label for="cb-default-thinking">默认思考等级</label>
              <input id="cb-default-thinking" class="input" name="default_thinking"
                placeholder="留空跟随模型（可选：minimal / low / medium / high / xhigh / max）" />
            </div>
            <div class="plugin-field">
              <label for="cb-cli-path">CLI 可执行文件路径</label>
              <input id="cb-cli-path" class="input" name="cli_path"
                placeholder="留空自动探测 codebuddy / cbc" />
            </div>
            <div class="plugin-actions">
              <button type="submit" class="btn btn-sm btn-primary">保存设置</button>
              <span class="cb-status-inline" data-settings-status></span>
            </div>
          </form>
        </div>
      `;

      const summaryEl = root.querySelector("[data-current-summary]");
      const badgeEl = root.querySelector("[data-current-badge]");
      const checkinStatusEl = root.querySelector("[data-checkin-status]");
      const autoCheckbox = root.querySelector("[data-auto-checkin]");
      const labelInput = root.querySelector("[data-label-input]");
      const listEl = root.querySelector("[data-account-list]");
      const cliForm = root.querySelector("[data-cli-form]");
      const settingsStatusEl = root.querySelector("[data-settings-status]");

      let busy = false;
      let latestState = null;

      function syncSettingsInputs() {
        const s = ctx.settings.get();
        autoCheckbox.checked = s.auto_checkin !== false;
        cliForm.elements.astrism_prompt.checked = s.astrism_prompt !== false;
        cliForm.elements.permission_mode.value = s.permission_mode || "";
        cliForm.elements.default_thinking.value = s.default_thinking || "";
        cliForm.elements.cli_path.value = s.cli_path || "";
      }

      function setBusy(flag) {
        busy = flag;
        root.querySelectorAll("button[data-act]").forEach((btn) => {
          btn.disabled = flag;
        });
      }

      function setNotice(text, isError = false) {
        checkinStatusEl.textContent = text || "";
        checkinStatusEl.classList.toggle("is-error", Boolean(isError));
      }

      function renderState(state) {
        latestState = state;
        const cur = state?.current;
        if (!cur) {
          summaryEl.textContent = "未检测到本机 CodeBuddy 登录凭证，请先在终端运行 codebuddy 登录。";
          badgeEl.textContent = "未登录";
          badgeEl.className = "cb-badge is-warn";
        } else {
          const name = cur.label ? `${cur.label} (${cur.nickname})` : cur.nickname;
          const exp = formatExpiry(cur.expiresAt, cur.expired);
          summaryEl.textContent = `${name} · ${shortUid(cur.uid)} · ${cur.domain}${exp ? ` · ${exp}` : ""}`;
          if (cur.expired) {
            badgeEl.textContent = "凭证过期";
            badgeEl.className = "cb-badge is-error";
          } else if (cur.checkedInToday) {
            badgeEl.textContent = "今日已签";
            badgeEl.className = "cb-badge is-ok";
          } else {
            badgeEl.textContent = "待签到";
            badgeEl.className = "cb-badge";
          }
        }

        const accounts = Array.isArray(state?.accounts) ? state.accounts : [];
        if (!accounts.length) {
          listEl.innerHTML = `<div class="cb-empty">尚未保存账号。点击上方「保存当前账号」即可加入多账号列表。</div>`;
          return;
        }
        listEl.innerHTML = accounts
          .map((acc) => {
            const title = acc.label || acc.nickname || shortUid(acc.uid);
            const subParts = [];
            if (acc.label && acc.nickname && acc.label !== acc.nickname) subParts.push(acc.nickname);
            subParts.push(shortUid(acc.uid));
            const exp = formatExpiry(acc.expiresAt, acc.expired);
            if (exp) subParts.push(exp);
            if (acc.lastCheckinMsg) subParts.push(acc.lastCheckinMsg);
            return `
              <div class="cb-account-item ${acc.active ? "is-active" : ""}">
                <div class="cb-account-meta">
                  <div class="cb-account-name">
                    <span>${esc(title)}</span>
                    ${acc.active ? `<span class="cb-pill is-active">当前</span>` : ""}
                    ${acc.checkedInToday ? `<span class="cb-pill is-ok">今日已签</span>` : `<span class="cb-pill">未签到</span>`}
                    ${acc.expired ? `<span class="cb-pill is-error">已过期</span>` : ""}
                  </div>
                  <div class="cb-account-sub">${esc(subParts.join(" · "))}</div>
                </div>
                <div class="cb-account-ops">
                  ${acc.active ? "" : `<button type="button" class="btn btn-sm" data-act="switch" data-uid="${esc(acc.uid)}">切换</button>`}
                  <button type="button" class="btn btn-sm" data-act="checkin-one" data-uid="${esc(acc.uid)}">签到</button>
                  <button type="button" class="btn btn-sm btn-danger" data-act="delete" data-uid="${esc(acc.uid)}">删除</button>
                </div>
              </div>
            `;
          })
          .join("");
      }

      async function refresh() {
        if (busy) return;
        setBusy(true);
        try {
          const state = await ctx.call("accounts_state", {});
          if (!root.isConnected) return;
          renderState(state);
        } catch (err) {
          if (root.isConnected) setNotice(String(err?.message || err), true);
        } finally {
          if (root.isConnected) setBusy(false);
        }
      }

      async function runAction(fn) {
        if (busy) return;
        setBusy(true);
        setNotice("");
        try {
          await fn();
        } catch (err) {
          if (root.isConnected) setNotice(String(err?.message || err), true);
        } finally {
          if (root.isConnected) setBusy(false);
        }
      }

      autoCheckbox.addEventListener("change", async () => {
        try {
          await ctx.settings.update({ auto_checkin: autoCheckbox.checked });
          setNotice(autoCheckbox.checked ? "已开启自动每日签到" : "已关闭自动每日签到");
        } catch (err) {
          setNotice(String(err?.message || err), true);
        }
      });

      cliForm.addEventListener("submit", async (e) => {
        e.preventDefault();
        settingsStatusEl.textContent = "保存中…";
        try {
          await ctx.settings.update({
            astrism_prompt: cliForm.elements.astrism_prompt.checked,
            permission_mode: cliForm.elements.permission_mode.value.trim(),
            default_thinking: cliForm.elements.default_thinking.value.trim(),
            cli_path: cliForm.elements.cli_path.value.trim(),
          });
          if (root.isConnected) settingsStatusEl.textContent = "已保存";
        } catch (err) {
          if (root.isConnected) settingsStatusEl.textContent = String(err?.message || err);
        }
      });

      root.addEventListener("click", async (e) => {
        const btn = e.target.closest("button[data-act]");
        if (!btn || busy) return;
        const act = btn.dataset.act;
        const uid = btn.dataset.uid || "";

        if (act === "refresh") {
          await refresh();
          return;
        }
        if (act === "checkin") {
          await runAction(async () => {
            const res = await ctx.call("checkin", {});
            if (!root.isConnected) return;
            renderState(res.state);
            const r = res.result;
            setNotice(`${r.nickname}：${r.msg}`, r.status === "error");
          });
          return;
        }
        if (act === "checkin-one" && uid) {
          await runAction(async () => {
            const res = await ctx.call("checkin", { uid });
            if (!root.isConnected) return;
            renderState(res.state);
            const r = res.result;
            setNotice(`${r.nickname}：${r.msg}`, r.status === "error");
          });
          return;
        }
        if (act === "checkin-all") {
          await runAction(async () => {
            const res = await ctx.call("checkin_all", {});
            if (!root.isConnected) return;
            renderState(res.state);
            const list = res.results || [];
            const okCount = list.filter((r) => r.checkedInToday).length;
            const errCount = list.filter((r) => r.status === "error").length;
            setNotice(
              `全部签到完成：${okCount}/${list.length} 已签到${errCount ? `，${errCount} 个失败` : ""}`,
              errCount > 0 && okCount === 0,
            );
          });
          return;
        }
        if (act === "save") {
          await runAction(async () => {
            const label = labelInput.value.trim();
            const state = await ctx.call("save_account", { label });
            if (!root.isConnected) return;
            labelInput.value = "";
            renderState(state);
            setNotice("已保存当前 CodeBuddy 账号到轮换列表");
          });
          return;
        }
        if (act === "switch" && uid) {
          await runAction(async () => {
            const state = await ctx.call("switch_account", { uid });
            if (!root.isConnected) return;
            renderState(state);
            const curName = state?.current?.label || state?.current?.nickname || shortUid(uid);
            setNotice(`已切换为：${curName}（新会话立即生效）`);
          });
          return;
        }
        if (act === "rotate") {
          await runAction(async () => {
            const res = await ctx.call("rotate_account", {});
            if (!root.isConnected) return;
            renderState(res.state);
            setNotice(`已轮换到下一个账号：${res.switchedName}`);
          });
          return;
        }
        if (act === "delete" && uid) {
          const target = latestState?.accounts?.find((a) => a.uid === uid);
          const name = target?.label || target?.nickname || shortUid(uid);
          const confirmed = await showConfirmDialog({
            title: `从轮换列表移除「${name}」？`,
            message: "仅从 Astrism 本地账号列表移除，不会注销当前 CLI 登录。",
            confirmLabel: "移除",
            danger: true,
          });
          if (!confirmed || !root.isConnected) return;
          await runAction(async () => {
            const state = await ctx.call("delete_account", { uid });
            if (!root.isConnected) return;
            renderState(state);
            setNotice(`已移除：${name}`);
          });
        }
      });

      syncSettingsInputs();
      const unsub = ctx.settings.onChange(syncSettingsInputs);
      void refresh();
      return () => unsub();
    },
  };
}

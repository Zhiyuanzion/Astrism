import { mail } from "./mail.js";
import { showConfirmDialog } from "astrism/scripts/ui-utils.js";

export function activate(ctx) {
  ctx.services.provide("trace:mail", mail);
  return {
    mountSettings(root) {
      root.innerHTML = `<form class="plugin-form" autocomplete="off">
        <div class="plugin-field">
          <label>脱敏记忆 <small data-count></small></label>
          <input class="input" type="password" placeholder="添加敏感内容" aria-label="添加敏感内容" autocomplete="off" />
        </div>
        <div class="plugin-actions">
          <button type="submit" class="btn btn-sm btn-primary">记住</button>
          <button type="button" class="btn btn-sm btn-danger" data-clear-memory>清除记忆</button>
        </div>
        <div role="status" data-status></div>
      </form>`;
      const form = root.querySelector("form");
      const input = form.querySelector("input");
      const status = form.querySelector("[data-status]");
      const count = form.querySelector("[data-count]");
      let pending = false;
      async function run(command, params) {
        if (pending) return;
        pending = true;
        for (const el of form.elements) el.disabled = true;
        status.textContent = "";
        try {
          const result = await ctx.call(command, params);
          if (!root.isConnected) return;
          count.textContent = `${result.memory} 条指纹`;
          status.textContent = "";
        } catch (e) {
          if (root.isConnected) status.textContent = String(e?.message || e);
        } finally {
          pending = false;
          for (const el of form.elements) el.disabled = false;
        }
      }
      form.addEventListener("submit", e => {
        e.preventDefault();
        const value = input.value;
        if (!value) return;
        input.value = "";
        void run("remember", { value });
      });
      form.querySelector("[data-clear-memory]").addEventListener("click", async () => {
        if (await showConfirmDialog({ title: "清除脱敏记忆？", confirmLabel: "清除", danger: true })) {
          if (root.isConnected) void run("clear");
        }
      });
      void run("status");
    },
  };
}

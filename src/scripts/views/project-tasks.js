import { api } from "../api.js";
import { ensureToken } from "./project-files.js";
import { localFilePath } from "./file-preview.js";

export const taskNames = {run:"运行",build:"构建",test:"测试",debug:"调试"};
export async function terminalArgs({id,cwd}) {
  const token = id.startsWith("project:") ? await ensureToken(localFilePath(cwd)) : undefined;
  return {sessionId:id,project:cwd,token};
}
const key = cwd => "astrism.pro.tasks:"+(/^[a-z]:|^\\\\/i.test(cwd) ? cwd.toLowerCase() : cwd);

function overrides(cwd) {
  try { return JSON.parse(localStorage.getItem(key(cwd))) || {}; } catch { return {}; }
}
export async function taskCommands(context) {
  return {...await api.projectTerminalCommands(await terminalArgs(context)),...overrides(context.cwd)};
}

export async function editTasks(context, kind, same) {
  const defaults = await api.projectTerminalCommands(await terminalArgs(context));
  if (!same()) return;
  const {cwd} = context, custom = overrides(cwd);
  const dialog = document.createElement("dialog");
  dialog.className = "run-confirm project-tasks";
  dialog.setAttribute("aria-label","项目任务");
  dialog.innerHTML = `<form><strong>项目任务</strong><p data-path></p>
    <p>自定义命令仅保存在本机，按工作目录区分。留空沿用项目清单。任务会在本地终端执行，请确认项目和命令可信。</p>
    ${Object.entries(taskNames).filter(([name])=>!context.terminalKinds || context.terminalKinds.includes(name)).map(([name,title])=>`<label>${title}<input class="input" spellcheck="false" name="${name}"></label>`).join("")}
    <p data-debug></p><p role="status"></p>
    <div><button type="button" class="btn btn-sm" data-auto>恢复自动检测</button>
      <button type="button" class="btn btn-sm" data-close>取消</button>
      <button type="submit" class="btn btn-sm btn-primary">${kind ? "保存并"+taskNames[kind] : "保存"}</button></div>
    </form>`;
  const form = dialog.querySelector("form"), status = form.querySelector("[role=status]");
  form.querySelector("[data-path]").textContent = cwd;
  form.querySelector("[data-debug]").textContent = defaults.debug_hint || "调试需要可用的交互式调试器，例如 python -m pdb main.py 或 node inspect index.js。";
  for (const name of Object.keys(taskNames)) {
    if (!form.elements[name]) continue;
    form.elements[name].value = custom[name] || "";
    form.elements[name].placeholder = defaults[name] || "未检测到，输入命令";
  }
  form.querySelector("[data-close]").onclick = () => dialog.close();
  form.querySelector("[data-auto]").onclick = () => form.reset();
  document.body.append(dialog);
  dialog.showModal();
  if (kind) form.elements[kind].focus();
  return new Promise(resolve=>{
    let command = null;
    dialog.onclose = () => {dialog.remove(); resolve(command);};
    form.onsubmit = e => {
      e.preventDefault();
      const values = {...(context.terminalKinds ? Object.fromEntries(Object.entries(custom).filter(([name]) => !context.terminalKinds.includes(name))) : {}),...Object.fromEntries([...new FormData(form)].map(([k,v])=>[k,v.trim()]).filter(([,v])=>v))};
      if (!same()) {status.textContent="项目已切换，请重新打开。"; return;}
      if (kind && !values[kind] && !defaults[kind]) {status.textContent="请填写"+taskNames[kind]+"命令。";return;}
      try {
        if (Object.keys(values).length) localStorage.setItem(key(cwd),JSON.stringify(values));
        else localStorage.removeItem(key(cwd));
      } catch(error) {status.textContent=String(error);return;}
      command = kind ? values[kind] || defaults[kind] : null;
      dialog.close();
    };
  });
}

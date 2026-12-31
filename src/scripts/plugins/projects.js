// Project profiles are provided by runtime packages, not built-in product modes.
import { api } from "../api.js";
import { localFilePath, renderFileContent, releaseFilePreview, appendFileActions } from "../views/file-preview.js";
import { ensureToken } from "../views/project-files.js";

const profiles = new Map(), assignments = new Map(), pending = new Map();
const rootKey = path => /^[a-z]:|^\\\\/i.test(path) ? path.toLowerCase() : path;
const change = path => window.dispatchEvent(new CustomEvent("astrism:project-profile", {detail:{path}}));
export function registerProjectProfile(owner, spec) {
  if (!spec || spec.id !== owner || profiles.has(owner) || !Array.isArray(spec.panes)) throw Error("Invalid project profile");
  profiles.set(owner, spec);
  change(null);
  return () => { if (profiles.get(owner) === spec) {profiles.delete(owner);change(null);} };
}
export function projectProfileOptions() { return [...profiles.values()]; }
// The workspace selection is a creation preset, not a conversion of any existing project.
const MODE_KEY = "astrism.project-profile-mode";
let preferredProfile = localStorage.getItem(MODE_KEY) || "";
export function selectedProjectMode() { return profiles.get(preferredProfile) || null; }
export function selectProjectMode(id = "") {
  if (id && !profiles.has(id)) throw Error("项目插件不可用");
  preferredProfile = id;
  if (id) localStorage.setItem(MODE_KEY,id); else localStorage.removeItem(MODE_KEY);
  window.dispatchEvent(new CustomEvent("astrism:project-mode"));
}
export function workspaceModes() {
  return [{id:"core",name:"Core"},{id:"pro",name:"Pro"},...projectProfileOptions()];
}
export function nextWorkspaceMode(interfaceMode) {
  const modes=workspaceModes(), current=selectedProjectMode()?.id || interfaceMode;
  return modes[(modes.findIndex(mode=>mode.id===current)+1)%modes.length];
}
export function cachedProjectProfile(path) {
  const saved = assignments.get(rootKey(localFilePath(path)));
  return saved ? {...saved, spec:profiles.get(saved.id)} : null;
}
export async function loadProjectProfile(path) {
  const root = localFilePath(path);
  if (!root) return null;
  const key = rootKey(root);
  if (assignments.has(key)) return cachedProjectProfile(root);
  if (!pending.has(key)) {
    pending.set(key, (async()=>{
      const value = await api.projectExtensionProfile(await ensureToken(root));
      assignments.set(key, value ?? null);
    })().finally(()=>pending.delete(key)));
  }
  await pending.get(key);
  return cachedProjectProfile(root);
}
export async function assignProjectProfile(path, id) {
  const root = localFilePath(path), spec = profiles.get(id);
  if (!root || !spec) throw Error("项目或插件不可用");
  const {name,hide,terminalKinds} = spec;
  const value=await api.projectExtensionProfile(await ensureToken(root),{id,name,hide,terminalKinds});
  assignments.set(rootKey(root),value);
  change(root);
  return cachedProjectProfile(root);
}
export function projectContext(path, name, id) {
  const root = localFilePath(path);
  const token = () => ensureToken(root);
  return Object.freeze({
    path:root, name:name || root.split(/[\\/]/).filter(Boolean).at(-1),
    read: async key => api.projectExtensionData(await token(),id,key),
    write: async (key,value) => {await api.projectExtensionData(await token(),id,key,value);},
    list: async (relative=".") => api.projectFilesList(await token(),relative || "."),
    preview: async relative => api.projectFilesPreview(await token(),relative),
    async readText(relative) {
      const file=await api.projectFilesPreview(await token(),relative);
      if (file.kind!=="text") throw Error("请选择文本数据文件");
      if (!file.truncated) return file.text;
      let offset=0,decoder;const parts=[];
      while(offset<file.size) {
        const result=await api.localFileChunk(file.path,offset);
        const bytes=result instanceof Uint8Array?result:new Uint8Array(result);
        if (!bytes.length) throw Error("文件读取不完整");
        if (!decoder) {
          const encoding=bytes[0]===0xff&&bytes[1]===0xfe?"utf-16le":bytes[0]===0xfe&&bytes[1]===0xff?"utf-16be":"utf-8";
          decoder=new TextDecoder(encoding,{fatal:true});
        }
        const part=bytes.subarray(0,Math.min(bytes.length,file.size-offset));
        parts.push(decoder.decode(part,{stream:true}));offset+=part.length;
      }
      parts.push(decoder.decode());return parts.join("");
    },
    openFile: async relative => {
      const file=await api.projectFilesPreview(await token(),relative);
      const modal=document.createElement("dialog"), title=document.createElement("header"), body=document.createElement("div");
      modal.className="run-confirm";modal.style.cssText="width:min(960px,95vw);height:min(740px,90vh);display:flex;flex-direction:column";
      title.textContent=relative;
      appendFileActions(title,()=>file.path);
      const close=document.createElement("button");close.textContent="关闭";close.className="btn btn-sm";close.onclick=()=>modal.close();
      title.append(close);body.style.cssText="flex:1;min-height:0;overflow:auto";
      modal.append(title,body);modal.onclose=()=>{releaseFilePreview(body);modal.remove();};
      document.body.append(modal);modal.showModal();
      renderFileContent(body,file,{includeText:true});
    },
  });
}
export async function dispatchProjectRun(path,event) {
  const profile=await loadProjectProfile(path);
  if (profile?.spec?.onRun) await profile.spec.onRun(projectContext(path,null,profile.id),event);
}

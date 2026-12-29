import { api } from "../api.js";
import { createContextMenuController, showAlertDialog } from "../ui-utils.js";

const IMAGE = new Set(["image/png","image/jpeg","image/gif","image/webp","image/svg+xml","image/bmp","image/x-icon","image/avif"]);
const OFFICE = new Set(["docx","docm","pptx","pptm","xlsx","xlsm"]);
const mimeByExt = {png:"image/png",jpg:"image/jpeg",jpeg:"image/jpeg",gif:"image/gif",webp:"image/webp",svg:"image/svg+xml",bmp:"image/bmp",ico:"image/x-icon",avif:"image/avif",pdf:"application/pdf"};
const active = new WeakMap();
function node(tag,text,cls){const el=document.createElement(tag);if(text!=null)el.textContent=text;if(cls)el.className=cls;return el;}
function extension(name){return String(name||"").split(".").at(-1).toLowerCase();}
export function localFilePath(value){
  if(typeof value!=="string"||!value.trim()||/[\x00-\x1f]/.test(value))return "";
  let path=value.trim().replace(/^\\\\\?\\UNC\\/i,"\\\\").replace(/^\\\\\?\\/,"");
  if(/^file:\/\//i.test(path)){
    try{const u=new URL(path);path=decodeURIComponent(u.pathname);if(u.hostname&&u.hostname!=="localhost")path="//"+u.hostname+path;else if(/^\/[a-z]:\//i.test(path))path=path.slice(1);}catch{return "";}
  }
  if(/^[a-z]:[\\/]/i.test(path)||/^(?:\\\\|\/\/)[^\\/]/.test(path))return path.replaceAll("/","\\").replace(/\\+$/, "")+(/^[a-z]:[\\/]?$/i.test(path)?"\\":"");
  if(path.startsWith("/"))return path.replace(/\/+$/, "")||"/";
  return "";
}
export function absoluteFilePath(cwd,path){
  const abs=localFilePath(path);if(abs)return abs;
  const root=localFilePath(cwd);if(!root||typeof path!=="string"||!path||/^[a-z][a-z0-9+.-]*:/i.test(path))return "";
  const win=/^[a-z]:|^\\\\/i.test(root);return root.replace(/[\\/]+$/,"")+(win?"\\":"/")+(win?path.replaceAll("/","\\"):path.replaceAll("\\","/"));
}
export function relativeProjectFile(cwd,path){
  const root=localFilePath(cwd),absolute=localFilePath(path);if(!root||typeof path!=="string"||!path)return null;
  const win=/^[a-z]:|^\\\\/i.test(root);let rel=path.replaceAll("\\","/");
  if(absolute){const a=absolute.replaceAll("\\","/"),prefix=root.replaceAll("\\","/").replace(/\/+$/,"")+"/";if(!(win?a.toLowerCase().startsWith(prefix.toLowerCase()):a.startsWith(prefix)))return null;rel=a.slice(prefix.length);}
  if(/^[a-z][a-z0-9+.-]*:/i.test(rel))return null;
  const parts=[];for(const part of rel.split("/")){if(!part||part===".")continue;if(part===".."){if(!parts.length)return null;parts.pop();}else parts.push(part);}
  return parts.length?parts.join("/"):null;
}
function report(e){void showAlertDialog({title:"文件操作失败",message:String(e?.message||e)});}
export async function fileAction(path,action){try{await api.localFileAction(path,action);}catch(e){report(e);}}
const menu=createContextMenuController();
export function openFileContextMenu(event,path,open){
  if(!path)return;event.preventDefault();event.stopPropagation();
  menu.open({anchor:menu.anchorFromEvent(event,event.target),header:path,items:[
    {label:"打开",onSelect:()=>open?void open():void fileAction(path,"open")},
    {label:"复制路径",onSelect:()=>void api.copyText(path).catch(report)},
    {label:"浏览器打开",onSelect:()=>void fileAction(path,"browser")},
    {separator:true},{label:"在文件管理器显示",onSelect:()=>void fileAction(path,"reveal")},
    {label:"默认应用打开",onSelect:()=>void fileAction(path,"open")},
  ]});
}
export function appendFileActions(host,getPath){
  const wrap=node("span",null,"file-preview-actions");
  for(const [label,action]of [["在文件管理器显示","reveal"],["默认应用打开","open"]]){const b=node("button",label,"btn btn-sm");b.type="button";b.onclick=()=>{const path=getPath();if(path)void fileAction(path,action);};wrap.append(b);}
  host.append(wrap);return wrap;
}
export function releaseFilePreview(area){const state=active.get(area);if(!state)return;state.cancelled=true;if(state.url)URL.revokeObjectURL(state.url);active.delete(area);}
function decode(data){const raw=atob(data);const bytes=new Uint8Array(raw.length);for(let i=0;i<raw.length;i++)bytes[i]=raw.charCodeAt(i);return bytes;}
async function mediaBlob(file,state){
  if(file.data!=null)return new Blob([decode(file.data)],{type:file.mime});
  const parts=[];let offset=0;
  while(offset<file.size&&!state.cancelled){
    const result=await api.localFileChunk(file.path,offset);
    if(state.cancelled)return null;
    const bytes=result instanceof Uint8Array?result:new Uint8Array(result);
    if(!bytes.length)throw Error("文件读取不完整，可能已被移动或修改。");
    const count=Math.min(bytes.length,file.size-offset);parts.push(bytes.subarray(0,count));offset+=count;
  }
  return state.cancelled?null:new Blob(parts,{type:file.mime});
}
function documentContent(area,file){
  const container=node("div",null,"file-document-preview");
  if(!file.sections?.length)container.append(node("p","没有可提取的文本内容，可使用默认应用查看原文。","pf-hint"));
  for(const section of file.sections||[]){
    const block=node("section",null,"file-document-section");block.append(node("h3",section.title||"文档"));
    if(Array.isArray(section.rows)){
      const table=node("table",null,"file-document-table"),body=node("tbody");
      for(const row of section.rows){const tr=node("tr");for(const cell of row)tr.append(node("td",String(cell??"")));body.append(tr);}table.append(body);const scroll=node("div",null,"file-document-table-scroll");scroll.append(table);block.append(scroll);
    }else block.append(node("pre",section.text||""));
    container.append(block);
  }
  if(file.truncated)container.append(node("p","已显示部分内容，可使用默认应用打开完整文档。","pf-hint"));
  area.replaceChildren(container);
}
function renderPdf(area,file,state){
  const wrap=node("div",null,"file-pdf-preview"),toolbar=node("div",null,"file-pdf-toolbar"),image=node("img"),status=node("span","正在渲染 PDF…");
  const prev=node("button","上一页","btn btn-sm"),next=node("button","下一页","btn btn-sm");
  prev.type=next.type="button";prev.disabled=next.disabled=true;status.setAttribute("role","status");toolbar.append(prev,status,next);wrap.append(toolbar,image);area.replaceChildren(wrap);
  let page=0,count=0,revision=0;
  async function show(index){
    const req=++revision;prev.disabled=next.disabled=true;status.textContent="正在渲染…";
    try{
      const result=await api.localPdfPage(file.path,file.data,index);
      if(state.cancelled||req!==revision)return;
      page=result.page;count=result.page_count;
      if(state.url)URL.revokeObjectURL(state.url);
      state.url=URL.createObjectURL(new Blob([decode(result.data)],{type:"image/png"}));
      image.src=state.url;image.alt=(file.name||"PDF")+" · "+(page+1);
      status.textContent=(page+1)+" / "+count;prev.disabled=page===0;next.disabled=page+1>=count;
    }catch(e){if(!state.cancelled&&req===revision){image.removeAttribute("src");status.textContent=String(e?.message||e)+" 可使用默认应用打开。";}}
  }
  prev.onclick=()=>void show(page-1);next.onclick=()=>void show(page+1);void show(0);
}
// Return false for plain project source so its existing line/diff viewer can
// render it. The same renderer handles message attachments and project media.
export function renderFileContent(area,input,{includeText=false}={}){
  releaseFilePreview(area);
  let file={...input};const ext=extension(file.name||file.path);
  if(!file.kind){
    if(OFFICE.has(ext))file.kind="office_bytes";
    else if(IMAGE.has(file.mime)||IMAGE.has(mimeByExt[ext])){file.kind="image";if(!IMAGE.has(file.mime))file.mime=mimeByExt[ext];}
    else if(file.mime==="application/pdf"||ext==="pdf"){file.kind="pdf";file.mime="application/pdf";}
    else if(file.data!=null){try{const bytes=decode(file.data);let charset="utf-8";if(bytes[0]===255&&bytes[1]===254)charset="utf-16le";else if(bytes[0]===254&&bytes[1]===255)charset="utf-16be";if(charset==="utf-8"&&bytes.includes(0))throw Error("binary");file={...file,kind:"text",text:new TextDecoder(charset,{fatal:true}).decode(bytes)};}catch{file.kind="metadata";}}
  }
  if(file.kind==="text"){
    if(!includeText)return false;
    area.replaceChildren(node("pre",file.text??""));if(file.truncated)area.append(node("p","已显示部分内容，可使用默认应用打开完整文件。","pf-hint"));return true;
  }
  if(file.kind==="document"){documentContent(area,file);return true;}
  if(file.kind==="office_bytes"){
    const state={cancelled:false};active.set(area,state);area.replaceChildren(node("p","正在解析文档…","pf-hint"));
    api.attachmentDocumentPreview(file.name,file.data).then(doc=>{if(!state.cancelled)documentContent(area,doc);}).catch(e=>{if(!state.cancelled)area.replaceChildren(node("p",String(e?.message||e),"pf-hint"));});return true;
  }
  if(file.kind==="pdf"){const state={cancelled:false,url:null};active.set(area,state);renderPdf(area,file,state);return true;}
  if(file.kind==="image"){
    const state={cancelled:false,url:null};active.set(area,state);area.replaceChildren(node("p","正在读取…","pf-hint"));
    mediaBlob(file,state).then(blob=>{
      if(!blob||state.cancelled)return;state.url=URL.createObjectURL(blob);
      const img=node("img");img.alt=file.name||"图片";img.onerror=()=>{if(!state.cancelled)area.replaceChildren(node("p","图片无法解码，可尝试默认应用打开。","pf-hint"));};img.src=state.url;area.replaceChildren(img);
    }).catch(e=>{if(!state.cancelled)area.replaceChildren(node("p",String(e?.message||e),"pf-hint"));});return true;
  }
  area.replaceChildren(node("p",file.reason||"此格式暂不支持内嵌预览，可以使用默认应用打开。","pf-hint"));return true;
}

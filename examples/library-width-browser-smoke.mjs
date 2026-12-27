import { createServer } from "node:http";
import { readFile, mkdtemp } from "node:fs/promises";
import { spawn } from "node:child_process";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";
const root=process.argv[2]?resolve(process.argv[2]):fileURLToPath(new URL("../",import.meta.url));
const page=String.raw`<!doctype html><style>.herdr-layout{width:1200px;display:grid;grid-template-columns:var(--library-width,248px) minmax(0,1fr)}</style><div id="root"></div><pre id="result">RUNNING</pre><script type="module">
const eq=(a,b,m)=>{if(a!==b)throw Error(m+": "+JSON.stringify(a)+" expected="+JSON.stringify(b))};
try {
const {createLibrary}=await import('/src/scripts/views/chat-library.js');
const {installLibrary}=await import('/src/scripts/views/library-actions.js');
let saved=null;const storage={getItem(){return saved},setItem(k,v){saved=v}};
const root=document.querySelector('#root');function mount(w=1200){
 root.innerHTML='<div class="herdr-layout" style="width:'+w+'px"><aside class="harness-sidebar"><div class="folder-section-head"><span></span><button id="btn-toggle-folders">toggle</button></div><div id="herdr-session-list"></div></aside><div class="harness-topbar"></div></div>';
 const lib=createLibrary(storage);installLibrary({lib,container:root,ctxMenu:{},rows:()=>[],folders:()=>[],selected:()=>null,open(){},refresh(){},rename(){},remove(){},onArchive(){},openNew(){},addFolder(){},currentPath:()=>"",controls:{},isVisible:()=>true,expand(){},settings(){},effort(){},fork(){},reference(){}});return lib;
}
const layout=()=>root.querySelector('.herdr-layout');
const width=()=>layout().style.getPropertyValue('--library-width');
const send=k=>root.querySelector('#library-grip').dispatchEvent(new KeyboardEvent('keydown',{key:k,bubbles:true,cancelable:true}));
let lib=mount();send('End');eq(width(),'720px','max width');eq(lib.prefs.width,720,'saved max');lib=mount();eq(width(),'720px','max restored after remount');
lib=mount(820);eq(width(),'460px','small window clamp');eq(lib.prefs.width,720,'preferred width retained');lib=mount();eq(width(),'720px','large window restores preferred width');
send('Home');eq(width(),'180px','min width');lib=mount();eq(width(),'180px','min restored after remount');
send('Enter');eq(width(),'','reset automatic');lib=mount();eq(width(),'','auto survives remount');
document.querySelector('#result').textContent='PASS width min/max persistence, smaller window clamp, reset';
}catch(e){document.querySelector('#result').textContent='FAIL '+e.stack}
</script>`;
const profile=await mkdtemp(join(tmpdir(),"astrism-draft-smoke-"));
const server=createServer(async(req,res)=>{try{const pathname=new URL(req.url,"http://127.0.0.1").pathname;if(pathname==="/"){res.writeHead(200,{"Content-Type":"text/html; charset=utf-8"});res.end(page);return}if(!/^\/src\/[a-zA-Z0-9_./-]+\.js$/.test(pathname)||pathname.split("/").includes(".."))throw Error("invalid source path");const file=resolve(root,"."+pathname); if(!file.startsWith(resolve(root)+"/")&&!file.startsWith(resolve(root)+"\\"))throw Error("invalid path");const content=await readFile(file);res.writeHead(200,{"Content-Type":file.endsWith(".js")?"text/javascript; charset=utf-8":"application/octet-stream"});res.end(content)}catch{res.writeHead(404);res.end()}});
await new Promise(r=>server.listen(0,"127.0.0.1",r));
try{
 const chrome=process.env.CHROME_PATH||"C:/Program Files/Google/Chrome/Application/chrome.exe";
 const child=spawn(chrome,["--headless=new","--disable-gpu","--no-first-run","--disable-background-networking","--user-data-dir="+profile,"--virtual-time-budget=3000","--dump-dom","http://127.0.0.1:"+server.address().port],{windowsHide:true});let out="";
 child.stdout.on("data",x=>out+=x); const code=await new Promise((r,j)=>{child.on("error",j);child.on("exit",r)});
 const match=out.match(/<pre id="result">([\s\S]*?)<\/pre>/);console.log(match?.[1]||"missing fixture exit "+code);if (!match?.[1]?.startsWith("PASS")) process.exitCode=1;
}finally{server.close()}

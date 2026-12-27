import { createServer } from "node:http";
import { readFile, mkdtemp } from "node:fs/promises";
import { spawn } from "node:child_process";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";
const root=process.argv[2]?resolve(process.argv[2]):fileURLToPath(new URL("../",import.meta.url));
const page=String.raw`<!doctype html><div id="root"><div class="herdr-layout"><aside class="harness-sidebar"><div class="folder-section-head"><span></span><button id="btn-toggle-folders">toggle</button></div><div id="herdr-session-list"><div class="folder-group"><div class="folder-header"><button class="folder-toggle" data-toggle-folder="f" aria-expanded="true">Folder</button></div><div class="folder-items"><div class="chat-line"><button class="conv-row" data-sid="a">A</button></div><div class="chat-line"><button class="conv-row" data-sid="b">B</button></div></div></div></div></aside><div class="harness-topbar"></div></div></div><pre id="result">RUNNING</pre><script type="module">
const ok=(v,m)=>{if(!v)throw Error(m)},eq=(a,b,m)=>ok(a===b,m+": "+JSON.stringify(a));
try {
 const {installLibrary}=await import("/src/scripts/views/library-actions.js");
 const root=document.querySelector("#root"),rows=[{sid:"a",key:"a"},{sid:"b",key:"b"}],actions=[];
 let selected="a",lib={prefs:{view:"folders",recent:[],last:"",hidden:false},owners:new Map(),sections:[],save(){}};
 let library;
 const open=(sid)=>{actions.push(sid);selected=sid;library.visit(sid)};
 library=installLibrary({lib,container:root,ctxMenu:{},rows:()=>rows,folders:()=>[],selected:()=>selected,open,refresh(){},rename(){},remove(){},onArchive(){},openNew(){},addFolder(){},currentPath:()=>"",controls:{},isVisible:()=>true,expand(){},settings(){},effort(){},fork(){},reference(){}});
 library.visit("a");open("b");
 const a=root.querySelector('[data-sid="a"]'),b=root.querySelector('[data-sid="b"]'),folder=root.querySelector(".folder-toggle");
 const key=(el,key,opts={})=>{el.focus();const e=new KeyboardEvent("keydown",{key,bubbles:true,cancelable:true,...opts});el.dispatchEvent(e);return e};
 eq(selected,"b","selected B");ok(!root.querySelector("#library-back").disabled,"back enabled");
 key(b,"ArrowLeft",{altKey:true});eq(selected,"a","Alt+Left navigates history from focused conversation");
 key(a,"ArrowRight",{altKey:true});eq(selected,"b","Alt+Right navigates forward from focused conversation");
 key(b,"ArrowLeft");eq(document.activeElement,folder,"plain Left focuses group");
 key(a,"ArrowDown");eq(document.activeElement,b,"plain Down still moves rows");
 key(b,"ArrowUp");eq(document.activeElement,a,"plain Up still moves rows");
 key(folder,"ArrowLeft",{altKey:true});eq(selected,"a","Alt+Left from group navigates history");
 eq(actions.join(","),"b,a,b,a","only history commands opened conversations");
 document.querySelector("#result").textContent="PASS Alt+Left/right history, group focus and row movement";
}catch(e){document.querySelector("#result").textContent="FAIL "+e.stack}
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

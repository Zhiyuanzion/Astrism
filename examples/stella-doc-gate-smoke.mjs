import { createServer } from "node:http";
import { readFile, mkdtemp } from "node:fs/promises";
import { spawn } from "node:child_process";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";
const root=process.argv[2]?resolve(process.argv[2]):fileURLToPath(new URL("../",import.meta.url));
const page=String.raw`<!doctype html><div id="root"></div><pre id="result">RUNNING</pre><script type="module">
const ok=(a,b)=>{if(!a)throw Error(b)};
const eq=(a,b,c)=>ok(a===b,c+": "+JSON.stringify(a));
try {
 const {store}=await import("/src/scripts/store.js");
 const {api}=await import("/src/scripts/api.js");
 const shared=await import("/src/scripts/views/stella-shared.js");
 const {renderDrawerBodyHtml,wireDrawerInteractions}=await import("/src/scripts/views/stella-drawer.js");
 const state={activeDoc:"SOUL.md"},body=document.querySelector("#root"),base={docs_dir:"fixture",soul_md:"old soul",agents_md:"old agents",user_md:"old user",memory_md:"old memory"};
 let disk={...base},reads=[],writes=[];
 store.nexus.docs={...base};
 api.nexusReadDocs=()=>new Promise((resolve,reject)=>reads.push({resolve,reject}));
 api.nexusWriteDoc=(name,value)=>new Promise((resolve,reject)=>writes.push({name,value,resolve,reject}));
 const render=()=>{body.innerHTML=renderDrawerBodyHtml("docs",state);wireDrawerInteractions(body,state,render,{})};
 const field=()=>body.querySelector("textarea"),edit=t=>{field().value=t;field().dispatchEvent(new Event("input",{bubbles:true}))};
 const click=s=>body.querySelector(s).click(),save=()=>click("[data-orch-doc-save]"),tab=n=>click('[data-orch-doc-tab="'+n+'"]');
 const tick=()=>new Promise(r=>setTimeout(r,0));
 const read=()=>shared.docsSnapshotGate ? shared.docsSnapshotGate.read() : api.nexusReadDocs().then(snapshot=>{store.nexus.docs=snapshot;return {accepted:true,snapshot}});
 const finishWrite=(i,key,value)=>{disk={...disk,[key]:value};writes[i].resolve({...disk})};
 render();
 const first=read();eq(reads.length,1,"started read");edit("fresh");save();await tick();eq(writes.length,1,"started write");
 if(shared.docsSnapshotGate){const suppressed=await read();eq(suppressed.accepted,false,"suppressed pending");}
 finishWrite(0,"soul_md","fresh");await tick();
 reads[0].resolve({...base});const firstResult=await first;eq(store.nexus.docs.soul_md,"fresh","stale snapshot not published");eq(firstResult.accepted,false,"stale read rejected");eq(reads.length,2,"explicit post-write read");
 reads[1].resolve({...disk});await tick();eq(field().value,"fresh","fresh text");
 const older=read(),newer=read();reads[3].resolve({...disk,user_md:"latest"});eq((await newer).accepted,true,"newer accepted");reads[2].resolve({...base});eq((await older).accepted,false,"older rejected");
 shared.applyNexusStateSnapshot({docs:base},{notify:false});eq(store.nexus.docs.user_md,"latest","unversioned state ignored");eq(reads.length,5,"authoritative refresh requested");reads[4].resolve({...disk,user_md:"external"});await tick();eq(store.nexus.docs.user_md,"external","external update accepted from authoritative read");
 edit("A");save();await tick();tab("AGENTS.md");edit("B");save();await tick();eq(writes.length,2,"second queued");
 finishWrite(1,"soul_md","A");await tick();eq(writes.length,3,"second starts");
 finishWrite(2,"agents_md","B");await tick();eq(reads.length,6,"one final refresh");edit("new draft");reads[5].resolve({...disk});await tick();eq(field().value,"new draft","draft survives final refresh");
 tab("SOUL.md");eq(field().value,"A","first write preserved");tab("AGENTS.md");eq(field().value,"new draft","second newer draft preserved");
 save();await tick();writes[3].reject(Error("fixture fail"));await tick();eq(reads.length,7,"refresh after failure");reads[6].reject(Error("read fail"));await tick();eq(field().value,"new draft","failed write draft survives");ok(!body.querySelector("[data-orch-doc-save]").disabled,"retry unlocked");
 document.querySelector("#result").textContent="PASS stale reads, ordering, ignored state, suppressed refresh, dirty draft, failed write/read";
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

import { createServer } from "node:http";
import { readFile, mkdtemp } from "node:fs/promises";
import { spawn } from "node:child_process";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";
const root=process.argv[2]?resolve(process.argv[2]):fileURLToPath(new URL("../",import.meta.url));
const page=String.raw`<!doctype html><div id="root"></div><pre id="result">RUNNING</pre><script type="module">
const check=(ok,reason)=>{if(!ok)throw Error(reason)};
const eq=(a,b,reason)=>check(a===b,reason+": "+JSON.stringify(a));
const result=document.querySelector("#result");
try {
 const {store}=await import("/src/scripts/store.js");
 const {api}=await import("/src/scripts/api.js");
 const {provideService}=await import("/src/scripts/plugins/services.js");
 const {sharedUiState}=await import("/src/scripts/views/stella-shared.js");
 const {renderChiefWorkspace}=await import("/src/scripts/views/stella.js");
 const panel=document.querySelector("#root"), messages=[], errors=[];
 window.addEventListener("unhandledrejection",e=>{errors.push(e.reason);e.preventDefault()});
 sharedUiState.chiefDrawerTab="missions"; store.nexus.docs.docs_dir="fixture";
 provideService({id:"fixture",phase:"active"},"modelGateway",{models:[{id:"fixture",display_name:"Fixture"}],summary:()=>""});
 let calls=[],refreshCalls=[];
 let askReject=false;
 api.nexusAskBrain=(text)=>new Promise((resolve,reject)=>calls.push({text,resolve,reject}));
 api.nexusLoadState=()=>new Promise((resolve,reject)=>refreshCalls.push({resolve,reject}));
 const render=()=>renderChiefWorkspace(panel,{onStateChange:render});
 const input=()=>panel.querySelector("#chief-input");
 const enterText=v=>{input().value=v; input().dispatchEvent(new Event("input",{bubbles:true}))};
 const click=s=>{const btn=panel.querySelector(s);check(btn,s);btn.click()};
 const settle=()=>new Promise(r=>setTimeout(r,0));
 const reset=()=>{calls=[];refreshCalls=[];store.nexus.brain_model="fixture";store.nexus.messages=[];store.nexus.thinking=false;sharedUiState.chiefDraft="";sharedUiState.chiefDraftError="";sharedUiState.chiefSendPending=false;panel.replaceChildren();render()};
 const cases=[];
 function test(name,fn){cases.push([name,fn])}
 test("starter prompt does not discard separate unsent typed draft",async()=>{
   reset();enterText("unrelated typed draft");
   click("[data-starter-idx]"); eq(calls.length,1,"starter call");
   calls[0].resolve({state:{brain_model:"fixture",messages:[],swarm_rooms:[]}});await settle();
   eq(input().value,"unrelated typed draft","typed draft after sending distinct starter");
 });
 test("failed starter preserves independent typed draft",async()=>{
   reset();enterText("unrelated draft");click("[data-starter-idx]");
   calls[0].reject(Error("mock failure"));await settle();
   eq(input().value,"unrelated draft","typed draft survives failed starter");
 });
 test("starter with no draft uses explicit retry on request failure",async()=>{
   reset();click("[data-starter-idx]");const original=calls[0].text;
   calls[0].reject(Error("mock failure"));await settle();
   eq(input().value,original,"failed starter retry restored");
 });
 test("refresh pending cannot re-enable composer prematurely",async()=>{
   reset();enterText("first");click("#chief-send-btn");
   calls[0].resolve({});await settle();eq(refreshCalls.length,1,"refresh deferred");
   render();check(input().disabled,"pending state refresh should not allow second send");
   enterText("second");click("#chief-send-btn");
   input().dispatchEvent(new KeyboardEvent("keydown",{key:"Enter",bubbles:true}));
   eq(calls.length,1,"no second send during refresh");
   refreshCalls[0].resolve({brain_model:"fixture",messages:[],swarm_rooms:[]});await settle();
   check(!input().disabled,"composer enabled after refresh settles");
   eq(input().value,"second","newer visible draft after refresh");
   click("#chief-send-btn");eq(calls.length,2,"new send after refresh");
   calls[1].resolve({state:{brain_model:"fixture",messages:[],swarm_rooms:[]}});await settle();
 });
 test("newer unsent draft retained if older send fails while switched",async()=>{
   reset();enterText("first");click("#chief-send-btn");panel.replaceChildren();render();
   // Simulate switching to another active element while the request is pending; its value is an explicit local edit.
   enterText("second");calls[0].reject(Error("mock"));await settle();
   eq(input().value,"second","newer draft kept");
 });
 let fails=0;for(const [name,fn] of cases){try{await fn();console.log(name)}catch(e){fails++;errors.push(name+" => "+e.message)}}
 result.textContent=(fails?"FAIL ":"PASS ")+cases.length+" cases; "+fails+" failures: "+errors.join(" | ");

}catch(err){result.textContent="FAIL "+(err.stack||err)}
</script>`;
const profile=await mkdtemp(join(tmpdir(),"astrism-draft-smoke-"));
const server=createServer(async(req,res)=>{try{const pathname=new URL(req.url,"http://127.0.0.1").pathname;if(pathname==="/"){res.writeHead(200,{"Content-Type":"text/html; charset=utf-8"});res.end(page);return}const file=resolve(root,"."+pathname); if(!file.startsWith(resolve(root)+"/")&&!file.startsWith(resolve(root)+"\\"))throw Error("invalid path");const content=await readFile(file);res.writeHead(200,{"Content-Type":file.endsWith(".js")?"text/javascript; charset=utf-8":"application/octet-stream"});res.end(content)}catch{res.writeHead(404);res.end()}});
await new Promise(r=>server.listen(0,"127.0.0.1",r));
try{
 const chrome=process.env.CHROME_PATH||"C:/Program Files/Google/Chrome/Application/chrome.exe";
 const child=spawn(chrome,["--headless=new","--disable-gpu","--no-first-run","--disable-background-networking","--user-data-dir="+profile,"--virtual-time-budget=3000","--dump-dom","http://127.0.0.1:"+server.address().port],{windowsHide:true});let out="";
 child.stdout.on("data",x=>out+=x); const code=await new Promise((r,j)=>{child.on("error",j);child.on("exit",r)});
 const match=out.match(/<pre id="result">([\s\S]*?)<\/pre>/);console.log(match?.[1]||"missing fixture exit "+code);if (!match?.[1]?.startsWith("PASS")) process.exitCode=1;
}finally{server.close()}

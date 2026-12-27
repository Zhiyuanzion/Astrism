import { createServer } from "node:http";
import { readFile, mkdtemp } from "node:fs/promises";
import { spawn } from "node:child_process";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";
const root=process.argv[2]?resolve(process.argv[2]):fileURLToPath(new URL("../",import.meta.url));
const page=String.raw`<!doctype html><div id="root"></div><pre id="result">RUNNING</pre><script type="module">
const eq=(a,b,m)=>{if(a!==b)throw Error(m+": "+JSON.stringify(a)+" expected="+JSON.stringify(b))};
try{
 const {installLibrarySearch}=await import('/src/scripts/views/library-search.js');
 const root=document.querySelector('#root'), rows=[{sid:'a',key:'a',session:{title:'\u0130 STEM <tag>',agent:'fixture'}},{sid:'b',key:'b',session:{title:'X \u0130 Y',agent:'fixture'}},{sid:'c',key:'c',session:{title:'\u0130\u0130 \u{1f600} Z',agent:'fixture'}},{sid:'d',key:'d',session:{title:'\u039f\u03a3 END',agent:'fixture'}}];
 const modal=(c,id)=>{const d=document.createElement('dialog');d.id=id;d.innerHTML='<section></section>';c.append(d);return d};
 const control=installLibrarySearch({container:root,modal,getSessions:()=>rows,select(){},find:{}});
 control.open();const input=document.querySelector('#herdr-session-query');
 function check(q,title,highlight){input.value=q;input.dispatchEvent(new Event('input',{bubbles:true}));const result=[...root.querySelectorAll('[data-session-result]')].find(b=>b.querySelector('span')?.textContent===title);if(!result)throw Error('not found '+title);eq(result.querySelector('mark')?.textContent,highlight,'highlight '+q);eq(result.querySelector('span').textContent,title,'exact displayed title');}
 check('STEM','\u0130 STEM <tag>','STEM');check('i','X \u0130 Y','\u0130');check('i\u0307','X \u0130 Y','\u0130');check('Z','\u0130\u0130 \u{1f600} Z','Z');check('\u03bf\u03c2','\u039f\u03a3 END','\u039f\u03a3');check('<tag>','\u0130 STEM <tag>','<tag>');
 document.querySelector('#result').textContent='PASS Unicode search highlight, case expansion, emoji, context casing, escaped text';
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

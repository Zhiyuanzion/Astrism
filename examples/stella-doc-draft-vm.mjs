import assert from 'node:assert/strict';
import fs from 'node:fs';
import vm from 'node:vm';
import {createDocsSnapshotGate} from '../src/scripts/views/docs-snapshot-gate.js';
const source = process.argv[2];
const base = {soul_md:'原始甲',agents_md:'原始乙',user_md:'原始丙',memory_md:'原始丁'};
let calls=[], backend={}, store={stella:{docs:{...base}}};
const api={stellaReadDocs:async()=>({...backend}),stellaWriteDoc:(doc,value)=>new Promise((resolve,reject)=>calls.push({doc,value,resolve:snapshot=>{backend={...snapshot};resolve(snapshot)},reject}))};
const docsSnapshotGate=createDocsSnapshotGate({readDocs:()=>api.stellaReadDocs(),writeDoc:(...args)=>api.stellaWriteDoc(...args),onAccepted:s=>{store.stella.docs=s}});
const ctx=vm.createContext({console,Map,Set});
const fake={
 './stella-shared.js':{downloads:()=>null,mirageService:()=>null,STEP_STATUS_MAP:{},formatAge:()=>'',applyStellaStateSnapshot:()=>{},docsSnapshotGate},
 '../api.js':{api}, '../memory-cloud.js':{renderMemoryCloudSvg:()=>''}, '../popover-select.js':{mountPopoverSelect:()=>{}},
 '../store.js':{store,escapeHtml:(s)=>String(s).replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;').replaceAll("'","&#39;")}
};
const mod=new vm.SourceTextModule(fs.readFileSync(source,'utf8'),{context:ctx});
await mod.link(spec=>new vm.SyntheticModule(Object.keys(fake[spec]),function(){for(const [k,v] of Object.entries(fake[spec]))this.setExport(k,v)},{context:ctx}));await mod.evaluate();
const {renderDrawerBodyHtml,wireDrawerInteractions}=mod.namespace;
const decode=s=>s.replaceAll('&lt;','<').replaceAll('&gt;','>').replaceAll('&quot;','"').replaceAll('&#39;',"'").replaceAll('&amp;','&');
let state,body;
const selector=s=>({closest:q=>q===s.tag?s:null});
function reset(){
 calls=[];backend={...base};store.stella.docs={...base};state={activeDoc:'SOUL.md'};body={querySelector(q){if(q==='#orch-doc-textarea')return this.text;if(q==='#orch-doc-tip')return this.tip;if(q==='[data-orch-doc-save]')return this.save;return null;}};
 render();
}
function render(){
 const html=renderDrawerBodyHtml('docs',state);
 const text=html.match(/<textarea[^>]*id="orch-doc-textarea"[^>]*>([\s\S]*?)<\/textarea>/)?.[1]??'';
 body.text={value:decode(text).replace(/^\n/,''),dataset:{orchDocName:state.activeDoc},addEventListener(type,fn){if(type==='input')this.oninput=fn;}};
 body.tip={textContent:decode(html.match(/id="orch-doc-tip">([\s\S]*?)<\/span>/)?.[1]??'')};
 body.save={disabled:/data-orch-doc-save="[^"]+"\s+disabled/.test(html),dataset:{orchDocSave:state.activeDoc},tag:'[data-orch-doc-save]'};
 wireDrawerInteractions(body,state,render,{});
}
function edit(s){body.text.value=s;body.text.oninput?.({target:body.text,currentTarget:body.text});body.oninput?.({target:body.text});}
function tab(doc){return body.onclick({target:selector({tag:'[data-orch-doc-tab]',dataset:{orchDocTab:doc}})});}
function save(){const p=body.onclick({target:selector(body.save)});return p;}
const tick=()=>new Promise(r=>setTimeout(r,0));
function value(){return body.text.value;}
let failed=0,passed=0;
async function check(name,fn){try{reset();await fn();passed++;console.log('PASS',name)}catch(e){failed++;console.log('FAIL',name,e.message)}}
await check('multiline draft across docs',async()=>{edit('\n甲\n第二行 <>&\n');await tab('AGENTS.md');edit('乙\n未保存');await tab('SOUL.md');assert.equal(value(),'\n甲\n第二行 <>&\n');await tab('AGENTS.md');assert.equal(value(),'乙\n未保存');});
await check('delayed save never erases newer same-doc input',async()=>{edit('第一次');const pending=save();await tick();edit('第二次\n未保存');calls[0].resolve({...base,soul_md:'第一次'});await pending;assert.equal(value(),'第二次\n未保存');});
await check('delayed save never erases another doc or shows wrong status',async()=>{edit('保存甲');const pending=save();await tick();await tab('AGENTS.md');edit('正在编辑乙');calls[0].resolve({...base,soul_md:'保存甲'});await pending;assert.equal(value(),'正在编辑乙');assert.ok(!body.tip.textContent.includes('已保存 SOUL.md'));await tab('SOUL.md');assert.equal(value(),'保存甲');});
await check('failure retains content and retry succeeds',async()=>{edit('失败再试\n内容');const pending=save();await tick();calls[0].reject(new Error('fixture failure'));await pending;assert.equal(value(),'失败再试\n内容');assert.ok(body.tip.textContent.includes('保存失败'));const retry=save();await tick();calls[1].resolve({...base,soul_md:'失败再试\n内容'});await retry;assert.equal(value(),'失败再试\n内容');});
await check('background repaint retains draft',async()=>{edit('重绘\n保留');store.stella.docs={...base,soul_md:'外部更新'};render();assert.equal(value(),'重绘\n保留');});
await check('overlapping saves of distinct docs preserve both',async()=>{edit('甲已改');const a=save();await tick();await tab('AGENTS.md');edit('乙已改');const b=save();await tick();assert.equal(calls.length,1);calls[0].resolve({...base,soul_md:'甲已改'});await a;await tick();calls[1].resolve({...backend,agents_md:'乙已改'});await b;assert.equal(store.stella.docs.soul_md,'甲已改');assert.equal(store.stella.docs.agents_md,'乙已改');assert.equal(value(),'乙已改');});
await check('same doc double click submits once',async()=>{edit('保存一次');const one=save();await tick();const two=save();assert.equal(calls.length,1);calls[0].resolve({...base,soul_md:'保存一次'});await one;await two;});
await check('empty draft remains empty across switch',async()=>{edit('');await tab('USER.md');await tab('SOUL.md');assert.equal(value(),'');});
await check('pending save survives tab redraw and keeps duplicate disabled',async()=>{edit('保存中');const a=save();await tick();await tab('USER.md');await tab('SOUL.md');assert.equal(body.save.disabled,true);await save();assert.equal(calls.length,1);calls[0].resolve({...base,soul_md:'保存中'});await a;assert.equal(body.save.disabled,false);});
await check('newer same-doc text remains dirty after successful older write',async()=>{edit('旧版本');const a=save();await tick();edit('最新版本');calls[0].resolve({...base,soul_md:'旧版本'});await a;assert.ok(body.tip.textContent.includes('未保存'));await tab('MEMORY.md');await tab('SOUL.md');assert.equal(value(),'最新版本');const b=save();await tick();assert.equal(calls[1].value,'最新版本');calls[1].resolve({...base,soul_md:'最新版本'});await b;assert.equal(value(),'最新版本');assert.ok(body.tip.textContent.includes('已保存'));});
await check('failure while away does not overwrite active document status',async()=>{edit('甲草稿');const a=save();await tick();await tab('AGENTS.md');edit('乙草稿');calls[0].reject(new Error('offline fixture'));await a;assert.equal(value(),'乙草稿');assert.ok(!body.tip.textContent.includes('保存失败'));await tab('SOUL.md');assert.equal(value(),'甲草稿');assert.ok(body.tip.textContent.includes('保存失败'));});
await check('clean doc receives refreshed snapshot; dirty doc remains local',async()=>{edit('甲草稿');await tab('AGENTS.md');store.stella.docs={...base,agents_md:'乙外部更新'};render();assert.equal(value(),'乙外部更新');await tab('SOUL.md');assert.equal(value(),'甲草稿');});

await check('reverted input becomes clean and reflects refreshed snapshot',async()=>{edit('temporary');edit(base.soul_md);assert.equal(state.documentEditor.drafts.has('SOUL.md'),false);store.stella.docs={...base,soul_md:'refreshed saved version'};render();assert.equal(value(),'refreshed saved version');});
await check('pending save followed by reverting old saved text still remains dirty',async()=>{edit('version A');const a=save();await tick();edit(base.soul_md);assert.equal(state.documentEditor.drafts.get('SOUL.md'),base.soul_md);calls[0].resolve({...base,soul_md:'version A'});await a;assert.equal(store.stella.docs.soul_md,'version A');assert.equal(value(),base.soul_md);assert.equal(state.documentEditor.drafts.has('SOUL.md'),true);const b=save();await tick();assert.equal(calls[1].value,base.soul_md);calls[1].resolve({...base});await b;assert.equal(state.documentEditor.drafts.has('SOUL.md'),false);});
await check('failed write with reversion to still-saved text drops false draft',async()=>{edit('version A');const a=save();await tick();edit(base.soul_md);calls[0].reject(new Error('fixture failure'));await a;assert.equal(state.documentEditor.drafts.has('SOUL.md'),false);store.stella.docs={...base,soul_md:'external saved after failed write'};render();assert.equal(value(),'external saved after failed write');});
await check('newer actual text equal to normalized returned save becomes clean',async()=>{edit(' version A ');const a=save();await tick();edit('version A');calls[0].resolve({...base,soul_md:'version A'});await a;assert.equal(value(),'version A');assert.equal(state.documentEditor.drafts.has('SOUL.md'),false);store.stella.docs={...base,soul_md:'updated'};render();assert.equal(value(),'updated');});
await check('normalization of accepted saved content is reflected in live field',async()=>{edit(' version A ');const a=save();await tick();calls[0].resolve({...base,soul_md:'version A'});await a;assert.equal(state.documentEditor.drafts.has('SOUL.md'),false);assert.equal(value(),'version A');});
console.log('TOTAL',passed,'passed',failed,'failed');process.exitCode=failed?1:0;
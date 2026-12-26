// Native invoke contract and global context regression (no model calls).
import assert from "node:assert/strict";
const calls = [];
globalThis.window = { __TAURI__: { core: { invoke: async (cmd,args) => { calls.push({cmd,args}); return {}; } } } };
globalThis.document = {documentElement:{dataset:{}}};
const kv = new Map();
globalThis.localStorage = { getItem:k=>kv.get(k) ?? null, setItem:(k,v)=>kv.set(k,v) };
const { store } = await import("../src/scripts/store.js");
const { api } = await import("../src/scripts/api.js");
const { buildLiveContextSnapshot } = await import("../src/scripts/views/stella-shared.js");
store.herdr.sessions = [{is_live:true,id:"secret-terminal",project:"D:\\UnrelatedProject",agent:"codex",status:"working",model:"example"}];
store.herdr.agentSessions = [{cwd:"D:\\OtherWorkspace"}];
store.herdr.online = true;
const context = buildLiveContextSnapshot();
assert(context.includes("活跃终端: 1"));
for (const word of ["UnrelatedProject","OtherWorkspace","secret-terminal","list_projects","example"])
  assert(!context.includes(word),`global snapshot exposes ${word}`);
await api.nexusAskBrain("你好",context);
assert.deepEqual(calls.at(-1),{cmd:"nexus_ask_brain",args:{message:"你好",liveContext:context,cwd:null,knownProjects:[]}});
const knownProjects = [{path:"D:\\Astrism",name:"Astrism"}];
await api.nexusAskBrain("查找 Astrism",context,{knownProjects});
assert.deepEqual(calls.at(-1).args.knownProjects,knownProjects);
assert(!calls.at(-1).args.liveContext.includes("Astrism"));
await api.nexusAskBrain("检查当前项目",context,{cwd:"D:\\Astrism"});
assert.equal(calls.at(-1).args.cwd,"D:\\Astrism");
console.log("Stella global scoped context and native API contract: PASS");

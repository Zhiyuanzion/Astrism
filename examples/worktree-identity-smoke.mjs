import { fileURLToPath } from "node:url";
import { runBrowserFixture } from "./browser-fixture.mjs";

await runBrowserFixture(fileURLToPath(new URL("../", import.meta.url)), String.raw`
<!doctype html><meta charset="utf-8"><main></main><pre id="result">RUNNING</pre>
<script type="module">
const q = selector => document.querySelector(selector);
const check = (ok, reason) => { if (!ok) throw Error(reason); };
const tick = () => new Promise(resolve => setTimeout(resolve, 0));
try {
  const {initAgentWorkspace} = await import("/src/scripts/views/agent-workspace.js");
  const rows = cwd => [
    {path:cwd, head:"a".repeat(40), branch:"main", primary:true, current:true},
    {path:cwd+"-task", head:"b".repeat(40), branch:"topic", primary:false, current:false},
  ].map(r => ({...r, locked:false, bare:false, missing:false}));
  let release, changed=false;
  const calls=[], opened=[];
  window.__TAURI__={core:{invoke:async (cmd,args)=>{
    check(cmd==="hub_worktrees", "unexpected command");
    calls.push(args);
    if(args.cwd==="/slow")await new Promise(resolve => {release=resolve});
    if(args.action==="open" && changed)throw Error("工作树已变化");
    return rows(args.cwd);
  }}};
  const panel=initAgentWorkspace(q("main"),path=>opened.push(path));
  panel.show("trees","/slow");
  panel.show("trees","/current");
  release();await tick();
  check(q("[data-rows]").textContent.includes("/current-task") &&
        !q("[data-rows]").textContent.includes("/slow"), "stale listing overwrote project");
  q("[data-open='1']").click();await tick();
  check(opened.join()==="/current-task","must open exact selected tree");
  const {current,primary,target}=calls.at(-1).expected;
  check(current.head==="a".repeat(40) && primary.path==="/current" &&
        target.path==="/current-task" && target.head==="b".repeat(40),"incomplete selection");
  changed=true;
  q("[data-open='1']").click();await tick();
  check(opened.length===1 && q(".br-message").textContent.includes("已变化"),"stale open proceeded");
  q("[data-remove]").click();await tick();
  check(q(".hub-confirm-message").textContent.includes("topic @ bbbbbbbbbbbb"),"missing branch");
  panel.show("trees","/next");await tick();
  q(".hub-confirm-ok").click();await tick();
  check(!calls.some(c=>c.action==="remove"),"old confirmation crossed project");
  q("[data-remove]").click();await tick();q(".hub-confirm-ok").click();await tick();
  check(calls.at(-1).action==="remove" && calls.at(-1).expected.target.path==="/next-task",
        "confirmation did not bind target");
  const form=q("[data-add]");
  form.elements.branch.value="feat/new";
  form.elements.branch.dispatchEvent(new Event("input"));
  form.requestSubmit();await tick();
  const add = calls.at(-1);
  check(add.action==="create" && add.branch==="feat/new" && add.path==="/next-feat-new" &&
        add.expected.current.path==="/next" && !add.expected.target, "wrong creation source");
  q("#result").textContent="PASS Worktree command payload, delayed list, checked open, source-bound create and remove";
} catch (e) { q("#result").textContent="FAIL "+e.stack; }
</script>`);

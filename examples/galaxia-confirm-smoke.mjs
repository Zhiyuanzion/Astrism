import { fileURLToPath } from "node:url";
import { runBrowserFixture } from "./browser-fixture.mjs";

await runBrowserFixture(fileURLToPath(new URL("../", import.meta.url)), String.raw`
<!doctype html><meta charset="utf-8"><main></main><pre id="result">RUNNING</pre>
<script type="module">
const q = selector => document.querySelector(selector);
const check = (ok, reason) => { if (!ok) throw Error(reason); };
const tick = () => new Promise(resolve => setTimeout(resolve, 0));
try {
  const {store} = await import("/src/scripts/store.js");
  const {hiveStatus,hiveBusy} = await import("/src/scripts/views/galaxia.js");
  const {mountGalaxiaStarmap} = await import("/src/scripts/views/galaxia-starmap.js");
  const room = { id:"room-1", title:"test", project_dir:"/demo", members:[], messages:[],
    hive:{mode:"auto",status:"awaiting_confirm",paused:true,steps:[],dispersion_mode:"confirm",
      pending_dispersion:{ id:"plan-1", plan:"只更新缓存", created_at_ms:100, tasks:[
        { id:"t1", agent:"codex", role:"修改", task:"实现", files_boundary:["src/a.rs"], thinking:"high" },
        { id:"t2", agent:"codex", role:"检查", task:"复核", files_boundary:["src/b.rs"] }
      ]}}
  };
  check(hiveBusy(room) && hiveStatus(room)==="awaiting_confirm","waiting room looks finished");
  const tree = {base:{path:"/demo",head:"a".repeat(40),branch:"main"},path:"/task checkout",branch:"astrism/123"};
  room.hive.pending_dispersion.tasks[1].worktree=tree;
  store.stella.swarm_rooms=[room];
  const calls=[];
  window.__TAURI__={core:{invoke:async (cmd,args)=>{
    if (!cmd.startsWith("galaxia_")) return [];
    calls.push({cmd,args});
    return {...room,hive:{...room.hive,status:"running",pending_dispersion:null}};
  }}};
  const panel=mountGalaxiaStarmap(q("main"), {level:"session",room,roomId:room.id,projectPath:room.project_dir,
      onRoomUpdate:next=>{store.stella.swarm_rooms=[next]}});
  await tick();
  check(q("[data-disp-confirm]"),"the real HiveRun status must surface a waiting plan");
  check(q(".galaxia-disp-head").textContent.includes("只更新缓存"),"missing actual plan");
  check(q(".galaxia-scope-chip").textContent.includes("src/a.rs"),"files_boundary missing");
  const box=q("[data-disp-field=isolate]");
  check(box && !box.checked && box.parentElement.parentElement.textContent.includes(tree.path) &&
    box.parentElement.parentElement.textContent.includes("main @ aaaaaaaaaaaa"), "checkout must be opt-in with a pinned preview");
  box.click();
  q("[data-disp-remove='0']").click();
  check(q("[data-disp-field=isolate]").checked, "choice moved to a different task");
  q("[data-disp-scope-del]").click();
  const input=q("[data-disp-scope-input]");input.value="src/new.rs";
  input.dispatchEvent(new KeyboardEvent("keydown",{key:"Enter",bubbles:true}));
  q("[data-disp-confirm]").click();await tick();
  const {cmd,args}=calls[0];
  check(calls.length===1 && cmd==="galaxia_confirm_dispersion" && args.room_id===room.id &&
    args.project_dir==="/demo" && args.plan_id==="plan-1","unbound confirmation");
  check(args.tasks.length===1 && args.tasks[0].id==="t2" &&
    args.tasks[0].files_boundary.join()==="src/new.rs","edits reached the wrong task or scope");
  check(args.tasks[0].isolate && !("worktree" in args.tasks[0]),"only the decision may cross IPC");
  check(!q("[data-disp-confirm]"),"accepted plan still actionable");
  store.stella.swarm_rooms=[room];panel.refresh();
  const next=structuredClone(room);
  next.hive.pending_dispersion.id="plan-2";
  next.hive.pending_dispersion.tasks[0].task="replacement";
  store.stella.swarm_rooms=[next];
  q("[data-disp-confirm]").click();await tick();
  check(calls.length===1 && q("[data-disp-field=task]").value==="replacement","stale click affected replacement");
  check(!q("[data-disp-field=isolate]").checked, "new plan inherited checkout consent");
  const reason=q("[data-disp-reject-reason]");reason.value="重新拆分";
  reason.dispatchEvent(new Event("input",{bubbles:true}));
  q("[data-disp-reject]").click();await tick();
  check(calls.length===2 && calls[1].cmd==="galaxia_reject_dispersion" &&
    calls[1].args.reason==="重新拆分" && calls[1].args.plan_id==="plan-2","wrong rejection");
  const finished={...room,hive:{...room.hive,status:"completed",pending_dispersion:null,steps:[
    {id:"step-1",agent:"codex",kind:"delegate",task:"完成任务",status:"done",worktree:tree,
      worktree_state:"retained",files_boundary:["src/new.rs"],result:"ok"}
  ]}};
  store.stella.swarm_rooms=[finished];panel.refresh();
  q('[data-node-id="step-1"]').click();
  check(q("[data-task-worktree]")?.textContent.includes(tree.path) &&
    q(".galaxia-drawer-body").textContent.includes("src/new.rs"), "step lost checkout or scope");
  const {autonomousBoardHtml}=await import("/src/scripts/views/galaxia-boards.js");
  const board=autonomousBoardHtml(finished,null,t=>t,"",new Set());
  check(board.includes(tree.branch) && board.includes(tree.path) && board.includes("已保留"),
    "board lost retained checkout");
  store.stella.swarm_rooms=[{...room,hive:null}];panel.refresh();
  check(!q("[data-disp-confirm]"),"ordinary group got an approval");
  panel.destroy();
  q("#result").textContent="PASS Galaxia real HiveRun, scoped edits, worktree consent, stale decision, retained checkout, rejection and regular group";
} catch (e) { q("#result").textContent="FAIL "+e.stack; }
</script>`);

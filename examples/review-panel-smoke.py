"""Offline UI smoke: python examples/review-panel-smoke.py (Playwright + Chromium).
Only local fixture responses are served. No Tauri, provider or GitHub credentials.
"""
from pathlib import Path
from shutil import which
import os
from urllib.parse import urlparse
import mimetypes
from playwright.sync_api import sync_playwright, expect

src = Path(__file__).resolve().parents[1] / "src"
def serve(route):
    path = urlparse(route.request.url).path.strip("/")
    if path == "fixture":
        return route.fulfill(content_type="text/html", body='<meta charset="utf-8"><link rel="stylesheet" href="/styles/main.css"><main id="app"></main>')
    f = (src / path).resolve()
    if not f.is_relative_to(src) or not f.is_file():
        return route.abort()
    route.fulfill(path=f, content_type="text/javascript" if f.suffix == ".js" else (mimetypes.guess_type(str(f))[0] or "application/octet-stream"))

with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM_PATH") or which("chromium"), args=["--disable-gpu"])
    page = browser.new_page(viewport={"width":1200,"height":900})
    page.route("**/*",lambda r: serve(r) if urlparse(r.request.url).hostname=="fixture.test" else r.abort())
    page.set_default_timeout(4500)
    page.goto("http://fixture.test/fixture")
    page.evaluate("document.documentElement.dataset.interfaceMode='pro'")
    page.evaluate(r"""async () => {
      const {api}=await import("/scripts/api.js");
      window.ctx={sid:"chat-one",sent:[],ops:[],id:"first"};
      const cwd="C:\\fixture\\topic", file="新 file.js";
      api.worktrees=async()=>[{path:cwd,branch:"topic",head:"abcdef",primary:false,current:true}];
      api.reviewGit=async (cwd,op,args={})=>{
        if(op==="state")return {version:{branch:"topic",head:"0123456789",base:"main",base_head:"abc",staged_id:"s",remote:"example/project"},linked:true,working:[file],staged:[file],committed:[]};
        if(op==="diff")return {id:ctx.id,text:ctx.diff||"@@ -1,2 +1,3 @@\n x\n-old\n+new\n+++ example\n"};
        if(op==="pr_status"){
          ctx.lookups=(ctx.lookups||0)+1;
          if(!args.expected || args.expected.branch!=="topic")throw Error("missing Git version");
          if(ctx.offline)throw Error("offline");
          return {pr:{number:42,state:"OPEN",draft:true,head:"f".repeat(40),current:false,
            ci:"FAILURE",review:"CHANGES_REQUESTED",merge:"BLOCKED",total:3,
            checks:[{name:"Windows <img>",state:"FAILURE"},{name:"Unit",state:"IN_PROGRESS"}],
            url:"https://github.com/example/project/pull/42"}};
        }
        ctx.ops.push(op);return "fixture: "+op;
      };
      const {initAgentWorkspace}=await import("/scripts/views/agent-workspace.js");
      const workspace=initAgentWorkspace(document.querySelector("#app"),()=>{});
      workspace.show("trees",cwd);
      const {openGitReview}=await import("/scripts/views/git-review.js");
      window.chat=(sid)=>openGitReview({host:document.querySelector("#app"),cwd,target:{
        id:sid,label:sid,same:()=>ctx.sid===sid,valid:()=>ctx.sid===sid,send:t=>ctx.sent.push({sid,text:t})}});
    }""")
    page.get_by_role("button",name="审阅",exact=True).click()
    expect(page.get_by_text("要把行批注",exact=False)).to_be_visible()
    expect(page.locator("[data-compose] textarea")).to_have_count(0)
    page.get_by_role("button",name="Pull Request",exact=True).click()
    lookup=page.get_by_role("button",name="查询 PR / CI",exact=True)
    assert page.evaluate("ctx.lookups || 0") == 0
    lookup.click()
    checks=page.locator(".gr-checks")
    for text in ["#42", "远端提交与本地 HEAD 不同", "Windows <img> · FAILURE", "Unit · IN_PROGRESS", "2/3"]:
        expect(checks).to_contain_text(text)
    expect(checks.locator("img")).to_have_count(0)
    page.evaluate("ctx.offline=true")
    lookup.click()
    expect(checks).to_contain_text("offline")
    expect(checks).not_to_contain_text("FAILURE")
    assert page.evaluate("ctx.lookups") == 2 and page.evaluate("ctx.ops") == []
    print("PASS: explicit PR lookup, stale head, failed/partial checks, escaped text and offline failure without mutation.")
    page.get_by_label("PR 标题").fill("Fixture")
    page.get_by_role("button",name="提交 → 推送 → 开 PR",exact=True).click()
    page.get_by_role("button",name="取消",exact=True).click()
    assert page.evaluate("ctx.ops") == []
    page.get_by_role("button",name="提交 → 推送 → 开 PR",exact=True).click()
    expect(page.locator(".hub-confirm-message")).to_contain_text("example/project")
    page.locator(".hub-confirm-ok").click()
    assert page.evaluate("ctx.ops") == ["publish"]
    page.evaluate("() => { chat('chat-one') }")
    page.locator('.diff-added').first.click(timeout=3000)
    page.locator('.diff-added').last.click(modifiers=["Shift"])
    note=page.get_by_role("textbox",name="新 L2–3：写下修改意见");note.fill("给这个边界加用例")
    page.get_by_role("button",name="保存批注").click()
    assert not page.evaluate("ctx.sent")
    send=page.get_by_role("button",name="发送 1 条到原会话");send.click()
    # Switch during the app confirmation; no fallback to the new conversation.
    page.evaluate("ctx.sid='chat-two'");page.locator(".hub-confirm-ok").click()
    expect(page.get_by_role("status").last).to_contain_text("批注已保留")
    assert not page.evaluate("ctx.sent")
    page.evaluate("ctx.sid='chat-one'; ctx.id='changed'");send.click();page.locator(".hub-confirm-ok").click()
    expect(page.get_by_role("status").last).to_contain_text("差异已变化")
    assert not page.evaluate("ctx.sent")
    # The exact raw span is repeated. No guessed line or automatic delivery.
    page.evaluate(r"""ctx.diff="@@ -1,1 +1,5 @@\n x\n+new\n+++ example\n+new\n+++ example\n";""")
    page.get_by_role("button",name="重新定位").click()
    expect(page.get_by_role("status").last).to_contain_text("没有唯一匹配")
    page.locator(".diff-added").first.click()
    expect(page.locator("[data-compose] textarea")).to_have_value("给这个边界加用例")
    page.get_by_role("button",name="取消改选").click()
    assert not page.evaluate("ctx.sent")
    page.evaluate(r"""ctx.diff="@@ -8,2 +8,3 @@\n x\n-old\n+new\n+++ example\n";ctx.id="moved";""")
    page.get_by_role("button",name="重新定位").click()
    expect(page.get_by_role("status").last).to_contain_text("已定位至 L9–10")
    expect(page.locator(".gr-selected")).to_have_count(2)
    assert not page.evaluate("ctx.sent")
    send.click();page.locator(".hub-confirm-ok").click()
    expect(page.get_by_role("status").last).to_contain_text("已加入原对话")
    import json
    result=page.evaluate("ctx.sent");assert len(result)==1 and result[0]["sid"]=="chat-one"
    note=json.loads(result[0]["text"].split("\n",1)[1])["comments"][0]
    assert (note["file"],note["scope"],note["side"],note["start"],note["end"],note["context"]) == ("新 file.js","working","new",9,10,"+new\n+++ example")
    print("PASS: Worktree panel, confirmed/cancelled publish, inline range, stale diff, session switch, explicit delivery.")
    assert "exact" not in note and "source" not in note
    page.evaluate('ctx.diff=null;ctx.id="first"')
    # Real conversation entry + user-turn pipeline, intercept only its I/O boundary.
    page.evaluate(r"""async () => {
      const {closeGitReview}=await import("/scripts/views/git-review.js");closeGitReview();
      const {api}=await import("/scripts/api.js");
      const {store}=await import("/scripts/store.js");
      const {initHerdrView}=await import("/scripts/views/herdr.js");
      const sid="chat-review-exact";
      store.herdr.agentSessions=[{id:sid,cwd:"C:\\fixture\\topic",agent:"codex",title:"Review fixture",agent_session_id:"hub-fixture",created_ms:1,updated_ms:1}];
      store.herdr.logsBySession.set(sid,[{kind:"assistant",content:"fixture review context"}]);
      const view=initHerdrView(document.getElementById("app"));
      await view.selectSession(sid);
      api.herdrAgentSend=async(id,text)=>{window.transport={id,text};return {reply:"Fixture accepted",tools:[]}};
      const btn=document.createElement("button");
      btn.dataset.gitReview="";
      document.getElementById("herdr-chat-pane").appendChild(btn);
      btn.click();
    }""")
    page.locator(".diff-removed").click()
    page.get_by_role("textbox",name="旧 L2–2：写下修改意见").fill("请保留旧路径兼容性")
    page.get_by_role("button",name="保存批注").click()
    page.evaluate(r"""ctx.diff="@@ -11,2 +11,3 @@\n x\n-old\n+new\n+++ example\n";ctx.id="moved-old";""")
    page.get_by_role("button",name="重新定位").click()
    expect(page.locator(".gr-note")).to_contain_text("旧 L12–12")
    page.get_by_role("button",name="发送 1 条到原会话").click()
    page.locator(".hub-confirm-ok").click()
    page.wait_for_function("window.transport?.id==='chat-review-exact'")
    note=json.loads(page.evaluate("transport.text").split("\n",1)[1])["comments"][0]
    assert (note["side"],note["start"],note["end"],note["comment"])==("old",12,12,"请保留旧路径兼容性")
    print("PASS: real conversation review entry → old-line review → sendChatMessage → exact session transport.")
    browser.close()

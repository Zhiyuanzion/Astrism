"""Independent sidebar discussion while the main Aureole turn is pending."""
from pathlib import Path
from shutil import which
import os
from urllib.parse import urlparse
import mimetypes
import re
from playwright.sync_api import sync_playwright, expect

src = Path(__file__).resolve().parents[1] / "src"
def serve(route):
    url=urlparse(route.request.url)
    if url.hostname!="fixture.test":return route.abort()
    path=url.path.strip("/")
    if path=="fixture":
        return route.fulfill(content_type="text/html",body='<meta charset="utf-8">'+ "".join(re.findall(r'<link rel="stylesheet" href="styles/[^"]+" />',(src/"index.html").read_text()))+'<main id="app" style="height:100vh"></main>')
    f=(src/path).resolve()
    if not f.is_relative_to(src) or not f.is_file():return route.abort()
    route.fulfill(path=f,content_type="text/javascript" if f.suffix==".js" else mimetypes.guess_type(str(f))[0] or "application/octet-stream")

with sync_playwright() as pw:
    browser=pw.chromium.launch(executable_path=os.environ.get("CHROMIUM_PATH") or which("chromium"),args=["--disable-gpu"])
    page=browser.new_page(viewport={"width":1440,"height":900})
    page.route("**/*",serve)
    page.set_default_timeout(5000)
    errors=[]
    page.on("pageerror",lambda exc:errors.append(str(exc)))
    page.goto("http://fixture.test/fixture")
    page.evaluate(r"""async()=>{
      document.documentElement.dataset.interfaceMode="pro";
      const {api}=await import("/scripts/api.js");
      const {store}=await import("/scripts/store.js");
      const {initHerdrView}=await import("/scripts/views/herdr.js");
      window.browserCalls=[];
      api.browserPanel=async(sid,action,extra={})=>{browserCalls.push([sid,action,extra]);return {url:"http://localhost:3000"};};
      window.sideCalls=[]; window.mainCalls=[]; window.cancelCalls=[];
      api.herdrAgentCatalog=async()=>({source:"fixture",models:[{id:"full",label:"Full",thinking:["high"]}]});
      api.hypernovaGet=async id=>({session_id:id,enabled:false,phase:"idle",plan:[],notes:[],questions:[],collaboration_mode:"default",updated_at_ms:1});
      api.aureoleUserInputPending=async()=>[];
      store.herdr.agentSessions=[
        {id:"chat-main",cwd:"C:\\fixture",agent:"native",title:"Main",model:"full",thinking:"high",created_ms:1,updated_ms:1},
        {id:"chat-other",cwd:"C:\\other",agent:"native",title:"Other",model:"full",thinking:"high",created_ms:2,updated_ms:2}
      ];
      store.herdr.logsBySession.set("chat-main",[{kind:"assistant",content:"main snapshot"}]);
      store.herdr.logsBySession.set("chat-other",[{kind:"assistant",content:"other project"}]);
      api.herdrAgentList=async()=>store.herdr.agentSessions;
      api.herdrAgentSend=async(id,text)=>{mainCalls.push([id,text]);return new Promise(resolve=>window.finishMain=resolve);};
      api.aureoleSideChat=async(...args)=>{
        sideCalls.push(args);
        return new Promise((resolve,reject)=>{window.finishSide=resolve;window.failSide=reject;});
      };
      api.runningHerdrTurns=async()=>[...(mainCalls.length?[{session_id:"chat-main",run_id:"main-run"}]:[]),...(sideCalls.length?[{session_id:"side-chat:chat-main",run_id:"side-run"}]:[])];
      api.cancelHerdrTurn=async(id,run)=>{cancelCalls.push([id,run]);window.failSide(new Error("旁聊已停止"));return true;};
      window.store=store;
      window.view=initHerdrView(document.getElementById("app"));
      await view.selectSession("chat-main");
    }""")
    page.locator("#library-more").click()
    page.get_by_role("menuitem",name="开发浏览器",exact=True).click()
    browser_panel=page.locator("#dev-browser-panel")
    expect(browser_panel).to_be_visible()
    page.wait_for_function("browserCalls.some(c=>c[1]==='open')")
    browser_panel.locator("[data-browser-url]").fill("http://localhost:3000")
    browser_panel.get_by_role("button",name="打开",exact=True).click()
    page.wait_for_function("browserCalls.some(c=>c[1]==='navigate'&&c[2].url==='http://localhost:3000')")
    browser_panel.get_by_role("button",name="刷新",exact=True).click()
    page.wait_for_function("browserCalls.some(c=>c[1]==='reload')")
    browser_panel.get_by_role("button",name="关闭浏览器").click()
    expect(browser_panel).to_be_hidden()
    page.wait_for_function("browserCalls.some(c=>c[1]==='close'&&c[0]==='chat-main')")
    expect(page.locator("#herdr-sidechat-open")).to_be_hidden()
    expect(page.locator("#library-more")).to_be_visible()
    main=page.locator("#herdr-prompt-input")
    main.fill("main work")
    page.locator("#herdr-send-btn").click()
    page.wait_for_function("mainCalls.length===1")
    page.locator("#library-more").click()
    page.get_by_role("menuitem",name="旁聊",exact=True).click()
    panel=page.locator("#herdr-sidechat")
    expect(panel).to_be_visible()
    side=panel.get_by_role("textbox",name="旁聊消息")
    expect(side).to_be_enabled()
    side.fill("side question")
    panel.get_by_role("button",name="发送",exact=True).click()
    page.wait_for_function("sideCalls.length===1")
    assert page.evaluate("sideCalls[0][0]")== "chat-main"
    assert page.evaluate("sideCalls[0][3].some(m=>m.text==='main snapshot') && sideCalls[0][3].some(m=>m.text==='main work')")
    # Close/reopen; the pending side request survives without a main send.
    panel.get_by_role("button",name="关闭旁聊").click()
    expect(panel).to_be_hidden()
    page.locator("#library-more").click()
    page.get_by_role("menuitem",name="旁聊",exact=True).click()
    expect(panel).to_be_visible()
    panel.get_by_role("button",name="停止旁聊").click()
    expect(panel.get_by_role("status")).to_contain_text("旁聊已停止")
    assert page.evaluate("cancelCalls")== [["side-chat:chat-main","side-run"]]
    expect(side).to_have_value("side question")
    panel.get_by_role("button",name="发送",exact=True).click()
    page.wait_for_function("sideCalls.length===2")
    # Source change must neither display nor send the old chat in another project.
    page.evaluate("view.selectSession('chat-other')")
    expect(panel).to_be_hidden()
    page.evaluate("finishSide({reply:'side answer',actual_model:'full'})")
    page.evaluate("view.selectSession('chat-main')")
    expect(panel).to_contain_text("side answer")
    assert page.evaluate("mainCalls")== [["chat-main","main work"]]
    assert page.evaluate("!store.herdr.logsBySession.get('chat-main').some(m=>m.content==='side answer')")
    # Only an explicit quote transfers text, and only into the draft.
    panel.get_by_role("button",name="引用到主会话").click()
    expect(main).to_have_value(re.compile("side answer"))
    assert page.evaluate("mainCalls.length")==1
    page.evaluate("finishMain({reply:'main complete',tools:[]})")
    expect(page.locator("#herdr-chat-pane")).to_contain_text("main complete")
    expect(main).to_have_value(re.compile("side answer"))
    assert not errors,errors
    print("PASS sidebar snapshot, independent cancellation, source isolation and draft quotation")
    browser.close()

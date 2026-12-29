"""Interactive project-terminal UI using real xterm.js and a simulated IPC backend."""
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
    page.add_style_tag(url="http://fixture.test/assets/vendor/xterm/xterm.css")
    page.add_style_tag(url="http://fixture.test/styles/project-terminal.css")
    page.evaluate(r"""async()=>{
      document.documentElement.dataset.interfaceMode="pro";
      const {api}=await import("/scripts/api.js");
      const {store}=await import("/scripts/store.js");
      const {initHerdrView}=await import("/scripts/views/herdr.js");
      window.terminalCalls=[];
      let generation=0;const sent=new Set();
      api.projectTerminalOpen=async(sid,rows,cols)=>{
        terminalCalls.push([sid, "open", {rows,cols}]);return {terminal_id:String(++generation),cwd:sid==="chat-main"?"C:\fixture":"C:\other"};
      };
      api.projectTerminalAction=async(sid,id,action,extra={})=>{
        terminalCalls.push([sid,action,extra,id]);
        if(action==="read"){
          if(sent.has(id))return {data:"",exited:false};
          sent.add(id);return {data:btoa("\x1b[31mANSI output\x1b[0m\r\n$ "),exited:false};
        }
      };
      api.herdrAgentCatalog=async()=>({source:"fixture",models:[{id:"full",label:"Full",thinking:["high"]}]});
      api.hypernovaGet=async id=>({session_id:id,enabled:false,phase:"idle",plan:[],notes:[],questions:[],collaboration_mode:"default",updated_at_ms:1});
      api.aureoleUserInputPending=async()=>[];
      store.herdr.agentSessions=[
        {id:"chat-main",cwd:"C:\fixture",agent:"native",title:"Main",model:"full",thinking:"high",created_ms:1,updated_ms:1},
        {id:"chat-other",cwd:"C:\other",agent:"native",title:"Other",model:"full",thinking:"high",created_ms:2,updated_ms:2}
      ];
      api.herdrAgentList=async()=>store.herdr.agentSessions;
      window.view=initHerdrView(document.getElementById("app"));
      await view.selectSession("chat-main");
    }""")
    assert page.evaluate("typeof Terminal === 'undefined'")
    page.locator("#library-more").click()
    page.get_by_role("menuitem",name="项目终端",exact=True).click()
    panel=page.locator("#project-terminal-panel")
    expect(panel).to_be_visible()
    expect(panel.locator(".xterm-rows")).to_contain_text("ANSI output")
    assert panel.locator(".xterm-fg-1").count()>0
    assert page.evaluate("terminalCalls[0][2].rows > 1 && terminalCalls[0][2].cols > 1")
    screen=panel.locator(".xterm-helper-textarea")
    screen.focus()
    page.keyboard.type("pwd")
    page.keyboard.press("Enter")
    page.wait_for_function(r"terminalCalls.filter(c=>c[1]==='input').map(c=>atob(c[2].data)).join('')==='pwd\r'")
    panel.get_by_role("button",name="中断",exact=True).click()
    page.wait_for_function("terminalCalls.some(c=>c[1]==='interrupt')")
    before = page.evaluate("terminalCalls.filter(c=>c[1]==='resize').length")
    page.set_viewport_size({"width":1200,"height":740})
    page.wait_for_function("before=>terminalCalls.filter(c=>c[1]==='resize').length>before", arg=before)
    page.evaluate("view.switchToNewChat()")
    expect(panel).to_be_hidden()
    page.evaluate("view.selectSession('chat-main')")
    expect(panel).to_be_visible()
    assert page.evaluate("terminalCalls.filter(c=>c[0]==='chat-main'&&c[1]==='open').length===1")
    page.evaluate("view.selectSession('chat-other')")
    expect(panel).to_be_hidden()
    assert page.evaluate("!terminalCalls.some(c=>c[0]==='chat-main'&&c[1]==='close')")
    page.evaluate("view.selectSession('chat-main')")
    expect(panel).to_be_visible()
    expect(panel.locator(".project-terminal-instance:not([hidden]) .xterm-rows")).to_contain_text("ANSI output")
    assert page.evaluate("terminalCalls.filter(c=>c[0]==='chat-main'&&c[1]==='open').length===1")
    panel.locator(".project-terminal-instance:not([hidden]) .xterm-helper-textarea").focus()
    page.keyboard.type("same")
    page.wait_for_function("terminalCalls.some(c=>c[0]==='chat-main'&&c[1]==='input'&&c[3]==='1'&&atob(c[2].data)==='s')")
    page.evaluate("view.selectSession('chat-other')")
    expect(panel).to_be_hidden()
    page.locator("#library-more").click()
    page.get_by_role("menuitem",name="项目终端",exact=True).click()
    expect(panel).to_be_visible()
    page.wait_for_function("terminalCalls.some(c=>c[0]==='chat-other'&&c[1]==='open')")
    expect(panel.locator(".project-terminal-instance:not([hidden])")).to_have_count(1)
    panel.get_by_role("button",name="关闭并结束终端").click()
    expect(panel).to_be_hidden()
    page.wait_for_function("terminalCalls.some(c=>c[0]==='chat-other'&&c[1]==='close')")
    page.evaluate("view.selectSession('chat-main')")
    expect(panel).to_be_visible()
    expect(panel.locator(".xterm-rows")).to_contain_text("ANSI output")
    assert page.evaluate("!terminalCalls.some(c=>c[0]==='chat-main'&&c[1]==='close')")
    panel.get_by_role("button",name="关闭并结束终端").click()
    expect(panel).to_be_hidden()
    page.wait_for_function("terminalCalls.some(c=>c[0]==='chat-main'&&c[1]==='close'&&c[3]==='1')")
    assert not errors,errors
    print("PASS actual xterm ANSI rendering, keyboard input, interrupt, resize, separate persistent terminals, reuse original shell, explicit close")
    browser.close()

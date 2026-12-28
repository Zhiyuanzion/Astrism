"""Offline browser smoke through real Aureole chat/new chat composer; mock only command I/O."""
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
    page=browser.new_page(viewport={"width":1240,"height":900})
    page.route("**/*",serve)
    page.set_default_timeout(5000)
    errors=[]
    page.on("pageerror",lambda exc:errors.append(str(exc)))
    page.goto("http://fixture.test/fixture")
    page.evaluate(r"""async()=>{
      const {api}=await import("/scripts/api.js");
      const {store}=await import("/scripts/store.js");
      const {initHerdrView}=await import("/scripts/views/herdr.js");
      const catalog={source:"fixture",models:[{id:"full",label:"Full",thinking:["low","medium","high","xhigh","max"]},{id:"limited",label:"Limited",thinking:["medium","high"]},{id:"specific",label:"Provider specific",thinking:["low","minimal","persistent","ultra","off","none"]}]};
      const sid="chat-hn",other="chat-other",legacy="chat-legacy";
      let seq=0;
      window.calls=[];window.hn={session_id:sid,enabled:false,phase:"idle",network_allowed:false,allow_workspace_writes:false,route_group:null,wake_at_ms:null,plan:[],questions:[],updated_at_ms:++seq};
      let state=new Map([[sid,hn]]),groups=[],handlers=[];
      const oldCatalog=api.herdrAgentCatalog,oldListen=api.listen;
      api.herdrAgentCatalog=async agent=>agent==="native"?catalog:oldCatalog(agent);
      api.listen=(event,fn)=>{if(event==="hypernova-updated"){handlers.push(fn);return Promise.resolve(()=>{});}return oldListen(event,fn);};
      function emit(s){s.updated_at_ms=++seq;state.set(s.session_id,s);if(s.session_id===sid)window.hn=s;handlers.forEach(fn=>fn({payload:s}));return s;}
      window.emitPlan=()=>emit({...hn,enabled:true,phase:"awaiting_approval",goal:"验证实际路由",plan_revision:"r-exact",plan:[{id:"step",task:"读取上下文",status:"pending",complexity:"regular",agent:"native",model:"full",effort:"high"}]});
      api.hypernovaGet=async id=>state.get(id)||{session_id:id,enabled:false,phase:"idle",plan:[],questions:[],updated_at_ms:++seq};
      api.hypernovaConfigure=async(id,patch)=>{calls.push(["configure",id,patch]);return emit({...await api.hypernovaGet(id),...patch});};
      api.hypernovaListGroups=async()=>({groups});
      api.hypernovaUpsertGroup=async group=>{const g={...group,id:group.id||"g1"};groups=[g];calls.push(["group",g]);return g;};
      api.hypernovaApprove=async(id,rev)=>{calls.push(["approve",id,rev]);return emit({...state.get(id),phase:"approved"});};
      api.hypernovaCancel=async id=>{
        calls.push(["cancel",id]);
        await new Promise(resolve=>{window.finishCancel=resolve;});
        const result=emit({...state.get(id),phase:"cancelled"});
        window.finishExecution?.({reply:"fixture cancelled",tools:[]});
        return result;
      };
      api.cancelHerdrTurn=async (...args)=>{calls.push(["generic-stop",...args]);};
      api.interruptHerdr=async (...args)=>{calls.push(["generic-stop",...args]);};
      api.hypernovaWake=async id=>emit({...state.get(id),phase:"waiting"});
      api.herdrAgentSend=async(id,text,model,thinking)=>{
        calls.push(["send",id,text,model,thinking]);
        if(window.holdExecution&&id===sid&&text==="继续执行已审核计划"){
          emit({...state.get(id),phase:"executing"});
          return new Promise(resolve=>{window.finishExecution=resolve;});
        }
        return {reply:"fixture done",tools:[]};
      };
      api.herdrAgentCreate=async(agent,cwd,title,model,thinking)=>{
        const id="chat-hn-new";calls.push(["create",id,model,thinking]);
        return {id,agent,cwd,title,model,thinking,created_ms:2,updated_ms:2};
      };
      window.emitComplete=()=>emit({...hn,phase:"completed",lead_model:"full",lead_effort:"max",lead_actual_effort:null,lead_route_downgraded:true,plan:hn.plan.map(step=>({...step,status:"done",attempts:[{agent:"native",model:"full",effort:"high",status:"returned_with_downgrade",actual_model:"full",actual_effort:"low"}]}))});
      store.herdr.agentSessions=[{id:sid,cwd:"C:\fixture",agent:"native",title:"Aureole fixture",agent_session_id:"native-fixture",model:"full",thinking:"medium",created_ms:1,updated_ms:1},{id:other,cwd:"C:\fixture",agent:"codex",title:"Codex fixture",created_ms:1,updated_ms:1},{id:legacy,cwd:"C:\fixture",agent:"native",title:"Legacy fixture",model:"full",thinking:"legacy-custom",created_ms:1,updated_ms:1}];
      for(const id of [sid,other,legacy])store.herdr.logsBySession.set(id,[{kind:"assistant",content:"fixture context"}]);
      api.herdrAgentList=async()=>store.herdr.agentSessions;
      window.view=initHerdrView(document.getElementById("app"));
      await view.selectSession(sid);
    }""")
    trigger=page.locator("#chat-model-picker [data-mtp-trigger]")
    expect(trigger).to_be_enabled()
    expect(trigger).not_to_have_class("model-picker-trigger is-hypernova-mode")
    assert trigger.locator(".mtp-level").evaluate("el=>getComputedStyle(el).backgroundImage")=="none"
    trigger.click()
    orbit=page.locator("#chat-model-picker .aureole-effort")
    expect(orbit).to_be_visible()
    expect(orbit.locator("[data-hypernova-settings]")).to_be_hidden()
    # The label is positioned below the toggle, not part of rail alignment.
    rail=orbit.locator(".aureole-orbit-track").bounding_box()
    star=orbit.locator(".aureole-nova-four svg").bounding_box()
    assert abs((rail["y"]+rail["height"]/2)-(star["y"]+star["height"]/2))<=1
    assert 0 < star["x"]-(rail["x"]+rail["width"]) <= 24
    expect(orbit.locator("[data-extra-label]")).to_be_hidden()
    expect(orbit.locator("[data-orbit-index='1']")).to_have_attribute("aria-checked","true")
    expect(orbit.locator("[data-orbit-index='1']")).to_have_attribute("aria-label","月亮 · Medium")
    expect(orbit.locator(".aureole-orbit-stop.is-selected svg")).to_be_visible()
    page.locator("[data-orbit-index='1']").focus()
    page.keyboard.press("ArrowRight")
    expect(orbit.locator("[data-orbit-index='2']")).to_have_attribute("aria-checked","true")
    expect(orbit.locator("[data-orbit-index='2']")).to_have_attribute("aria-label","地球 · High")
    screenshot_dir=os.environ.get("ASTER_SCREENSHOTS")
    screenshot_menu=page.locator("#chat-model-picker [data-mtp-menu]")
    if screenshot_dir:
        orbit.locator("[data-orbit-index='1']").click()
        page.evaluate("document.activeElement.blur()")
        screenshot_menu.screenshot(path=str(Path(screenshot_dir)/"aureole-effort-moon.png"))
        orbit.locator("[data-orbit-index='2']").click()
        page.evaluate("document.activeElement.blur()")
        screenshot_menu.screenshot(path=str(Path(screenshot_dir)/"aureole-effort-earth.png"))
        page.evaluate("document.documentElement.dataset.theme='dark'")
        screenshot_menu.screenshot(path=str(Path(screenshot_dir)/"aureole-effort-earth-dark.png"))
        page.evaluate("document.documentElement.dataset.theme='light'")
    # Drag from Earth/High to Galaxy; release commits the enabled snapped tick.
    committed_label=trigger.locator(".mtp-level").inner_text()
    start=orbit.locator(".aureole-orbit-stop.is-selected").bounding_box()
    end=orbit.locator("[data-orbit-index='4']").bounding_box()
    page.mouse.move(start["x"]+start["width"]/2,start["y"]+start["height"]/2)
    page.mouse.down()
    page.mouse.move(end["x"]+end["width"]/2,end["y"]+end["height"]/2,steps=8)
    expect(orbit.locator(".aureole-orbit")).to_have_class("aureole-orbit is-scrubbing")
    expect(orbit.locator("[data-orbit-index='4']")).to_have_attribute("aria-checked","false")
    expect(orbit.locator("[data-orbit-index='2']")).to_have_attribute("aria-checked","true")
    expect(orbit.locator("[data-orbit-index='4']")).to_have_class(re.compile(r"\bis-selected\b"))
    expect(trigger.locator(".mtp-level")).to_have_text(committed_label)
    page.mouse.up()
    expect(orbit.locator("[data-orbit-index='4']")).to_have_attribute("aria-checked","true")
    expect(orbit).to_have_class("aureole-effort is-max")
    expect(orbit.locator("[data-orbit-label]")).to_have_text("Max")
    if screenshot_dir:
        page.evaluate("document.activeElement.blur()")
        screenshot_menu.screenshot(path=str(Path(screenshot_dir)/"aureole-effort-max.png"))
    # Fixed one-to-one Sun=XHigh, Galaxy=Max; no redundant precision dropdown.
    orbit.locator("[data-orbit-index='3']").click()
    expect(orbit.locator("[data-orbit-label]")).to_have_text("XHigh")
    expect(orbit.locator("[data-orbit-index='3']")).to_have_attribute("aria-label","太阳 · XHigh")
    expect(orbit.locator("[data-orbit-index='3']")).to_have_attribute("aria-checked","true")
    expect(orbit).not_to_have_class("aureole-effort is-max")
    orbit.locator("[data-orbit-index='4']").click()
    page.emulate_media(reduced_motion="reduce")
    assert orbit.locator(".aureole-orbit-stop.is-selected svg").evaluate("el=>getComputedStyle(el).animationName")=="none"
    page.emulate_media(reduced_motion="no-preference")
    toggle=orbit.get_by_role("switch",name="Hypernova")
    expect(toggle).to_be_enabled()
    toggle.click()
    expect(toggle).to_have_attribute("aria-checked","true")
    expect(orbit.locator(".aureole-nova-eight")).to_be_visible()
    assert orbit.locator(".aureole-nova-eight svg").evaluate("el=>parseFloat(getComputedStyle(el).width)") >= 36
    # The rail extends to the eight-point star using a CSS transition.
    # Wait for the fused geometry, rather than racing an animation frame.
    page.wait_for_function("""()=>{
      const host=document.querySelector("#chat-model-picker .aureole-effort");
      const rail=host.querySelector(".aureole-orbit-track").getBoundingClientRect();
      const star=host.querySelector(".aureole-nova-eight svg").getBoundingClientRect();
      return Math.abs(rail.right-(star.left+star.width/2))<=1;
    }""")
    rail=orbit.locator(".aureole-orbit-track").bounding_box()
    star=orbit.locator(".aureole-nova-eight svg").bounding_box()
    assert abs((rail["y"]+rail["height"]/2)-(star["y"]+star["height"]/2))<=1
    assert abs((rail["x"]+rail["width"])-(star["x"]+star["width"]/2))<=1
    expect(orbit.locator("[data-orbit-index='4']")).to_be_disabled()
    row=orbit.locator(".aureole-orbit").bounding_box()
    page.mouse.move(row["x"]+row["width"]/2,row["y"]+row["height"]/2)
    page.mouse.down()
    page.mouse.move(row["x"]+row["width"]*.1,row["y"]+row["height"]/2,steps=6)
    page.mouse.up()
    expect(toggle).to_have_attribute("aria-checked","true")
    expect(orbit.locator("[data-orbit-label]")).to_have_text("Hypernova")
    page.emulate_media(reduced_motion="reduce")
    assert orbit.locator(".aureole-orbit-track > i").evaluate("el=>getComputedStyle(el).animationName")=="none"
    screenshot_dir=os.environ.get("ASTER_SCREENSHOTS")
    if screenshot_dir:
        screenshot_menu.screenshot(path=str(Path(screenshot_dir)/"hypernova-light.png"))
        page.evaluate("document.documentElement.dataset.theme='dark'")
        screenshot_menu.screenshot(path=str(Path(screenshot_dir)/"hypernova-dark.png"))
    trigger.click()
    expect(screenshot_menu).to_be_hidden()
    expect(trigger.locator(".mtp-level")).to_have_text("Hypernova")
    assert "linear-gradient" in trigger.locator(".mtp-level").evaluate("el=>getComputedStyle(el).backgroundImage")
    if screenshot_dir:
        page.evaluate("document.activeElement.blur()")
        page.locator("#chat-composer-foot").screenshot(path=str(Path(screenshot_dir)/"hypernova-closed-dark.png"))
        page.evaluate("document.documentElement.dataset.theme='light'")
        page.locator("#chat-composer-foot").screenshot(path=str(Path(screenshot_dir)/"hypernova-closed-light.png"))
    trigger.click()
    expect(toggle).to_have_attribute("aria-checked","true")
    toggle.click()
    expect(toggle).to_have_attribute("aria-checked","false")
    expect(orbit.locator("[data-orbit-label]")).to_have_text("Max")
    assert trigger.locator(".mtp-level").evaluate("el=>getComputedStyle(el).backgroundImage")=="none"
    page.locator("[data-mtp-model-val='limited']").click()
    trigger.click()
    expect(orbit.locator("[data-orbit-index='0']")).to_be_disabled()
    expect(orbit.locator("[data-orbit-index='4']")).to_be_disabled()
    expect(orbit.locator("[data-orbit-index='2']")).to_be_enabled()
    start=orbit.locator("[data-orbit-index='2']").bounding_box()
    # Unsupported stops are hidden in the compact rail. Drag all the way
    # beyond the rail instead of trying to obtain a hidden element's geometry.
    expect(orbit.locator("[data-orbit-index='4']")).to_be_hidden()
    rail=orbit.locator(".aureole-orbit-track").bounding_box()
    page.mouse.move(start["x"]+start["width"]/2,start["y"]+start["height"]/2)
    page.mouse.down()
    page.mouse.move(rail["x"]+rail["width"]+8,start["y"]+start["height"]/2,steps=6)
    page.mouse.up()
    expect(orbit.locator("[data-orbit-label]")).to_have_text("High")
    expect(orbit.locator("[data-orbit-index='4']")).to_have_attribute("aria-checked","false")
    page.locator("[data-mtp-model-val='specific']").click()
    trigger.click()
    expect(orbit.locator("[data-extra-label]")).to_be_visible()
    assert orbit.locator("[data-extra-effort] option").evaluate_all("els=>els.map(el=>el.value)") == ["","minimal","persistent","ultra"]
    expect(orbit.locator("[data-orbit-index='0']")).to_have_attribute("aria-label","小行星 · Low")
    expect(orbit.locator("[data-orbit-index='1']")).to_be_disabled()
    orbit.locator("[data-extra-effort]").select_option("persistent")
    expect(orbit.locator("[data-orbit-label]")).to_have_text("持续")
    expect(orbit.locator(".is-selected")).to_have_count(0)
    orbit.locator("[data-orbit-index='0']").click()
    expect(orbit.locator("[data-orbit-label]")).to_have_text("Low")
    page.locator("[data-mtp-model-val='full']").click()
    trigger.click()
    # Chromium CDP supplies real touch events, rather than synthetic DOM
    # pointer events, to exercise pointer capture on a mobile-style gesture.
    cdp=page.context.new_cdp_session(page)
    cdp.send("Emulation.setTouchEmulationEnabled",{"enabled":True,"maxTouchPoints":1})
    start=orbit.locator("[data-orbit-index='1']").bounding_box()
    end=orbit.locator("[data-orbit-index='3']").bounding_box()
    def point(box):
        return {"x":box["x"]+box["width"]/2,"y":box["y"]+box["height"]/2}
    a,b=point(start),point(end)
    cdp.send("Input.dispatchTouchEvent",{"type":"touchStart","touchPoints":[a]})
    for i in range(1,7):
        cdp.send("Input.dispatchTouchEvent",{"type":"touchMove","touchPoints":[{"x":a["x"]+(b["x"]-a["x"])*i/6,"y":a["y"]}]})
    cdp.send("Input.dispatchTouchEvent",{"type":"touchEnd","touchPoints":[]})
    expect(orbit.locator("[data-orbit-label]")).to_have_text("XHigh")
    # Platform gesture cancellation must restore the committed tick, not
    # persist the visual preview.
    cdp.send("Input.dispatchTouchEvent",{"type":"touchStart","touchPoints":[b]})
    for i in range(1,7):
        cdp.send("Input.dispatchTouchEvent",{"type":"touchMove","touchPoints":[{"x":b["x"]+(a["x"]-b["x"])*i/6,"y":b["y"]}]})
    expect(orbit.locator("[data-orbit-index='3']")).to_have_attribute("aria-checked","true")
    expect(orbit.locator(".aureole-orbit")).to_have_class("aureole-orbit is-scrubbing")
    cdp.send("Input.dispatchTouchEvent",{"type":"touchCancel","touchPoints":[]})
    expect(orbit.locator("[data-orbit-label]")).to_have_text("XHigh")
    expect(orbit.locator(".aureole-orbit")).not_to_have_class("aureole-orbit is-scrubbing")
    cdp.send("Emulation.setTouchEmulationEnabled",{"enabled":False})
    cdp.detach()
    orbit.get_by_role("switch",name="Hypernova").click()
    orbit.locator("[data-hypernova-settings]").click()
    dialog=page.locator("#hypernova-settings-dialog")
    expect(dialog).to_be_visible()
    dialog.locator("[data-hn-group]").select_option("__new_hypernova_group")
    dialog.locator("[data-hn-group-name]").fill("Fixture group")
    for row in dialog.locator(".hn-tier").all():
        row.locator("[data-model]").select_option("full")
        row.locator("[data-effort]").select_option("high")
    dialog.locator("[data-hn-save-group]").click()
    expect(dialog.locator("[data-hn-group]")).to_have_value("g1")
    dialog.locator("[data-hn-apply]").click()
    expect(dialog).to_have_count(0)
    page.evaluate("emitPlan()")
    plan=page.locator("#herdr-pinned-plan [data-hypernova-plan]")
    expect(page.locator("#herdr-hn-top")).to_contain_text("验证实际路由")
    expect(plan).to_contain_text("full · high")
    expect(plan).not_to_contain_text("实际思考")
    # Close picker without dismissing plan; approve exact revision → same chat transport.
    if trigger.get_attribute("aria-expanded")=="true": trigger.click()
    plan.get_by_role("button",name="审核通过并授权执行").click()
    page.wait_for_function('calls.some(c=>c[0]==="send"&&c[1]==="chat-hn"&&c[2]==="继续执行已审核计划")')
    assert page.evaluate('calls.some(c=>c[0]==="approve"&&c[1]==="chat-hn"&&c[2]==="r-exact")')
    expect(plan.get_by_role("button",name="生成 Iris Boost 报告")).to_have_count(0)
    page.evaluate("emitComplete()")
    expect(plan).to_contain_text("请求思考：max · 实际思考：模型默认")
    expect(plan).to_contain_text("请求：full / high · 实际：full / low")
    expect(plan.get_by_role("button",name="生成 Iris Boost 报告")).to_be_enabled()
    plan.get_by_role("button",name="生成 Iris Boost 报告").click()
    page.wait_for_function('calls.some(c=>c[0]==="send"&&c[1]==="chat-hn"&&c[2]==="生成 Hypernova Iris 报告")')
    # A long approved send is still awaiting its transport when explicit
    # Hypernova cancellation is requested. No generic stop or duplicate cancel.
    page.evaluate("window.holdExecution=true;emitPlan()")
    plan.get_by_role("button",name="审核通过并授权执行").click()
    expect(plan).to_contain_text("执行中")
    cancel=plan.get_by_role("button",name="取消计划",exact=True)
    expect(cancel).to_be_enabled()
    cancel.click()
    expect(page.locator(".hub-confirm-dialog")).to_be_visible()
    page.locator(".hub-confirm-ok").click()
    page.wait_for_function("typeof window.finishCancel === \"function\"")
    expect(plan.get_by_role("button",name="取消处理中…")).to_be_disabled()
    assert page.evaluate('calls.filter(c=>c[0]==="cancel").map(c=>c[1])')==["chat-hn"]
    assert not page.evaluate('calls.some(c=>c[0]==="generic-stop")')
    page.evaluate("view.selectSession('chat-other')")
    expect(page.locator("#chat-model-picker [data-hypernova-toggle]")).to_have_count(0)
    expect(plan).to_be_hidden()
    page.evaluate("finishCancel()")
    expect(plan).to_be_hidden()
    page.evaluate("view.selectSession('chat-hn')")
    expect(plan).to_contain_text("已取消")
    expect(plan.get_by_role("button",name="取消计划",exact=True)).to_have_count(0)
    page.evaluate("view.selectSession('chat-other')")
    expect(page.locator("#chat-model-picker [data-hypernova-toggle]")).to_have_count(0)
    expect(plan).to_be_hidden()
    page.evaluate("view.selectSession('chat-legacy')")
    expect(trigger).to_be_enabled()
    trigger.click()
    expect(orbit.locator("[data-orbit-label]")).to_have_text("legacy-custom")
    expect(orbit.locator(".is-selected")).to_have_count(0)
    expect(orbit.locator("[data-orbit-hint]")).to_contain_text("原档位")
    expect(orbit.locator("[data-extra-label]")).to_be_hidden()
    assert not page.evaluate('calls.some(c=>c[1]==="chat-legacy")')
    trigger.click()
    page.evaluate("async()=>{await view.refresh();view.switchToNewChat('native')}")
    expect(page.locator("[data-pick-agent='native']")).to_be_visible()
    new_picker=page.locator("#new-chat-model-picker")
    expect(new_picker.locator("[data-mtp-trigger]")).to_be_enabled()
    new_picker.locator("[data-mtp-trigger]").click()
    new_picker.locator("[data-mtp-model-val='full']").click()
    new_picker.locator("[data-mtp-trigger]").click()
    new_picker.locator("[data-orbit-index='3']").click()
    new_picker.get_by_role("switch",name="Hypernova").click()
    expect(new_picker.get_by_role("switch",name="Hypernova")).to_have_attribute("aria-checked","true")
    new_picker.locator("[data-mtp-trigger]").click()
    page.locator("#new-chat-prompt").fill("新建 Hypernova")
    page.locator("#new-chat-form .send-circle-btn").click()
    page.wait_for_function('calls.some(c=>c[0]==="send"&&c[1]==="chat-hn-new")')
    order=page.evaluate('calls.filter(c=>c[1]==="chat-hn-new").map(c=>c[0])')
    assert order[:3]==["create","configure","send"], order
    assert not errors, errors
    print("PASS: real Aureole chat picker, five exact provider efforts, optional named extras, preserved legacy, keyboard, mouse/touch drag-snap, Max, Hypernova toggle/restore, reduced motion, group save, exact plan approval, completion-only report, active-stream exact cancellation, configure-before-first-send, and same-session send; Codex has no Hypernova control.")
    browser.close()

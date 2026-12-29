"""Start at the actual project hub. Stub only native I/O, never implement navigation here."""
import os
from pathlib import Path
from urllib.parse import unquote,urlparse
from playwright.sync_api import sync_playwright
root=Path(__file__).resolve().parents[1]/"src"
with sync_playwright() as pw:
    browser=pw.chromium.launch(executable_path=os.environ.get("ASTRISM_CHROMIUM_PATH"),args=["--disable-gpu"])
    page=browser.new_page(viewport={"width":1380,"height":880})
    errors=[]
    page.on("pageerror",lambda e:errors.append(str(e)))
    def serve(route):
        u=urlparse(route.request.url);f=(root/unquote(u.path).lstrip("/")).resolve()
        if u.hostname!="panel.test" or not f.is_relative_to(root):return route.abort()
        return route.fulfill(path=f) if f.is_file() else route.fulfill(status=404,body="Not found")
    page.route("**/*",serve)
    page.add_init_script("""localStorage.setItem('astrism.onboardingDone','1');
      localStorage.setItem('astrism.uiPrefs',JSON.stringify({interfaceMode:"pro"}));
      localStorage.setItem('astrism.recent-dirs',JSON.stringify(['D:/one','D:/two']));""")
    page.goto("http://panel.test/index.html",wait_until="domcontentloaded")
    page.locator("[data-subview=new_chat]").click()
    project=page.locator("[data-open-project]").first
    project.click()
    cwd=project.get_attribute("data-project-path")
    page.evaluate("""async cwd=>{
      const {api}=await import('/scripts/api.js'),{store}=await import('/scripts/store.js');
      const {applyStellaStateSnapshot}=await import('/scripts/views/stella-shared.js');
      applyStellaStateSnapshot(await api.galaxiaSetProjectDir("room-main",cwd));
      applyStellaStateSnapshot(await api.stellaSetBrain("fixture-only"));
      window.sent=[];window.receipts=[];window.evidence="v1";
      const scope={cwd,branch:"main",head:"h1",view_id:"project-1/main"};
      const card={id:"health",title:"健康检查",purpose:"确认服务是否就绪",provenance:"测试项目清单",evidence_count:1};
      const links={rooms:["room-main"],sessions:[],requirements:[]};
      api.irisFeatureCatalog=async (project,op,ref={})=>{
        if(project!==cwd)throw Error("wrong workspace");window.receipts.push(op);
        if(op==="list")return {scope,revision:"catalog-1",features:[card]};
        if(op==="understand_preview")return {packet:"offline-preview",materials:{evidence:[{id:0,symbol:"health",file:"api.py",line:3}]},next_offset:null};
        if(op==="understand"){if(ref.packet!=="offline-preview")throw Error("preview mismatch");return {count:1,next_offset:null};}
        if(ref.id!=="health"||ref.view_id!==scope.view_id||ref.head!=="h1"||ref.catalog_revision!=="catalog-1")throw Error("wrong card");
        if(ref.evidence_revision&&ref.evidence_revision!==window.evidence)throw Error("源码已变化，请重新打开功能卡");
        if(op==="link"){if(ref.kind!=="session")throw Error("unexpected link");links.sessions.push(ref.target);}
        else if(op!=="detail")throw Error("unexpected "+op);
        return {...card,scope,revision:"catalog-1",evidence_revision:window.evidence,evidence:[{path:"api.py",line:3,anchor:"def health()",note:"HTTP handler",status:"已定位"}],links,rooms:[{id:"room-main",title:"项目内的群聊",members:[]}],sessions:[],requirements:[],trail:[],dirty_files:[]};
      };
      api.projectFilesPick=async()=>({root:cwd,token:"feature-fixture"});
      api.projectFilesPreview=async(_token,path)=>{window.readSource=path;return {kind:"text",text:"# demo\\n@app.get('/health')\\ndef health(): pass",size:42};};
      api.stellaAskBrain=async(message,live,opts)=>{window.sent.push(["stella",live,opts]);return {state:await api.stellaLoadState()};};
      api.galaxiaPostMessage=async(id,msg,live,ref)=>{window.sent.push(["room",id,live,ref]);return api.stellaLoadState();};
      const create=api.herdrAgentCreate;api.herdrAgentCreate=async (...args)=>{window.created=args;return create(...args);};
    }""",cwd)
    modal=page.locator("dialog.iris-arch-dialog")
    def open_map():
        page.locator("#library-more").click()
        page.get_by_role("menuitem",name="功能地图",exact=True).click()
    def card():
        project.click()
        open_map()
        modal.get_by_role("heading",name="项目功能地图").wait_for()
        modal.locator("[data-feature-id=health]").click()
        modal.get_by_role("heading",name="健康检查").wait_for()
    project.click();open_map()
    modal.get_by_role("button",name="理解项目",exact=True).click()
    modal.get_by_text("本页将发给已配置的 Magpie 模型的资料",exact=True).wait_for()
    assert "understand" not in page.evaluate("window.receipts")
    modal.get_by_role("button",name="发送本页并生成功能候选").click()
    modal.get_by_text("此页得到 1 项可溯源候选。已到最后一页。",exact=True).wait_for()
    modal.locator("[data-feature-id=health]").click()
    modal.get_by_role("heading",name="健康检查").wait_for()
    page.evaluate("window.evidence='v2'")
    modal.get_by_role("button",name="查看源码").click()
    modal.get_by_role("alert").wait_for()
    assert not page.evaluate("window.readSource")
    modal.get_by_role("button",name="‹ 全部功能").click()
    modal.locator("[data-feature-id=health]").click()
    modal.get_by_role("button",name="查看源码").click()
    page.locator('[data-source-line="3"].is-intent-target').wait_for()
    assert page.evaluate("window.readSource")== "api.py"
    page.evaluate("""async()=>(await import('/scripts/views/project-files.js')).closeCodePreview()""")
    card()
    modal.get_by_role("button",name="问 Stella").click()
    page.locator("#chief-input").wait_for()
    assert "健康检查" in page.locator(".iris-feature-chip").inner_text()
    assert page.evaluate("window.sent")==[]
    page.locator("#chief-input").fill("怎么实现的？")
    page.locator("#chief-send-btn").click()
    page.wait_for_function("window.sent.length===1")
    stella=page.evaluate("window.sent[0]")
    assert stella[0:2]==["stella",None] and stella[2]["knownProjects"]==[] and stella[2]["cwd"]==cwd
    ref=stella[2]["irisFeature"]
    assert ref["id"]=="health" and ref["evidence_revision"]=="v2"
    card()
    modal.get_by_role("button",name="在群内讨论").click()
    page.locator("#galaxia-input").wait_for()
    assert "健康检查" in page.locator(".iris-feature-chip").inner_text()
    assert len(page.evaluate("window.sent"))==1
    page.locator("#galaxia-input").fill("@Codex 检查这个功能")
    page.locator("#galaxia-input").press("Enter")
    page.wait_for_function("window.sent.length===2")
    assert page.evaluate("window.sent[1]")==["room","room-main",None,ref]
    card()
    modal.get_by_role("button",name="新建 Aureole 会话").click()
    page.wait_for_function("window.created && window.receipts.includes('link')")
    assert page.evaluate("window.created.slice(0,2)")==["native",cwd]
    assert len(page.evaluate("window.sent"))==2
    assert not errors,errors
    browser.close()
print("PASS project → feature → verified source; stale source blocked; scoped Stella and room send only on click; explicitly linked Aureole session")

"""Real composer smoke for Aureole goal, structured question and revision-bound plan execution."""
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
      let sid="chat-collab", seq=0, states=new Map(), listeners=new Map();
      const empty=id=>({session_id:id,enabled:false,phase:"idle",plan:[],notes:[],questions:[],aster:{goal:"",collaboration_mode:"default",proposed_plan:null},updated_at_ms:++seq});
      const emit=(event,payload)=>{for(const fn of listeners.get(event)||[])fn({payload});};
      const put=s=>{s.updated_at_ms=++seq;states.set(s.session_id,s);emit("hypernova-updated",s);return s;};
      window.calls=[];
      const oldListen=api.listen;
      api.listen=(event,fn)=>{if(["hypernova-updated","aureole-user-input"].includes(event)){
        if(!listeners.has(event))listeners.set(event,[]);listeners.get(event).push(fn);return Promise.resolve(()=>{});
      }return oldListen(event,fn);};
      api.herdrAgentCatalog=async()=>({source:"fixture",models:[{id:"full",label:"Full",thinking:["high"]}]});
      api.hypernovaGet=async id=>states.get(id)||put(empty(id));
      api.hypernovaSetMode=async(id,mode)=>{const s=await api.hypernovaGet(id);return put({...s,aster:{...s.aster,collaboration_mode:mode,proposed_plan:null}});};
      api.hypernovaSetGoal=async(id,goal)=>{const s=await api.hypernovaGet(id);return put({...s,aster:{...s.aster,goal,proposed_plan:null}});};
      api.aureoleUserInputPending=async()=>[];
      api.aureoleUserInputResolve=async(id,answers,cancelled)=>{calls.push(["answer",id,answers,cancelled]);emit("aureole-user-input",[]);return true;};
      window.questions=()=>emit("aureole-user-input",[{session_id:sid,call_id:"call-fixture",questions:[
        {id:"scope",question:"Choose scope",isOther:false,options:[{label:"Selected"}]},
        {id:"notes",question:"Notes",isOther:true}
      ]}]);
      window.propose=async(revision,markdown)=>{const s=await api.hypernovaGet(sid);put({...s,aster:{...s.aster,collaboration_mode:"plan",proposed_plan:{revision,markdown}}});};
      window.invalidate=async()=>{const s=await api.hypernovaGet(sid);put({...s,aster:{...s.aster,proposed_plan:null}});};
      api.herdrAgentSend=async(id,text,model,thinking,attachments,approvalMode,acceptance)=>{
        calls.push(["send",id,text,acceptance,approvalMode]);
        if(acceptance){const s=await api.hypernovaGet(acceptance.source_session_id);put({...s,aster:{...s.aster,collaboration_mode:"default",proposed_plan:null}});}
        return {reply:"fixture completed",tools:[]};
      };
      api.herdrAgentCreate=async(agent,cwd,title,model,thinking)=>({id:"chat-fresh",agent,cwd,title,model,thinking,created_ms:2,updated_ms:2});
      api.herdrAgentList=async()=>store.herdr.agentSessions;
      store.herdr.agentSessions=[{id:sid,cwd:"C:\fixture",agent:"native",title:"Aureole fixture",model:"full",thinking:"high",created_ms:1,updated_ms:1}];
      store.herdr.logsBySession.set(sid,[{kind:"assistant",content:"fixture context"}]);
      window.view=initHerdrView(document.getElementById("app"));
      await view.selectSession(sid);
      await api.hypernovaSetGoal(sid,"Fixture goal");
    }""")
    expect(page.locator("#herdr-hn-top")).to_contain_text("Fixture goal")
    mode=page.locator("#herdr-collab-mode-btn")
    expect(mode).to_have_text("Default")
    mode.click()
    expect(mode).to_have_text("Plan · 只读")
    page.evaluate("questions()")
    panel=page.locator("[data-aureole-user-input]")
    submit=panel.get_by_role("button",name="提交回答")
    expect(submit).to_be_disabled()
    panel.locator("[data-aui-q='scope']").click()
    expect(submit).to_be_disabled()
    panel.locator("[data-aui-input='notes']").fill("keep original")
    expect(submit).to_be_enabled()
    submit.click()
    expect(panel).to_be_hidden()
    assert page.evaluate("calls.find(c=>c[0]==='answer')")[:3]==["answer","call-fixture",{"scope":["Selected"],"notes":["keep original"]}]
    plan=page.locator("[data-hypernova-plan]")
    page.evaluate("propose('old-rev','OLD')")
    expect(plan.get_by_role("button",name="当前上下文执行")).to_be_visible()
    page.evaluate("invalidate()")
    expect(plan.get_by_role("button",name="当前上下文执行")).to_have_count(0)
    page.evaluate("propose('approved-rev','EXACT MARKDOWN')")
    plan.get_by_role("button",name="当前上下文执行").click()
    page.wait_for_function("calls.some(c=>c[0]==='send'&&c[3]?.revision==='approved-rev')")
    sent=page.evaluate("calls.find(c=>c[0]==='send')")
    assert sent[1]=="chat-collab" and "EXACT MARKDOWN" in sent[2] and sent[3]=={"source_session_id":"chat-collab","revision":"approved-rev"}
    expect(mode).to_have_text("Default")
    page.evaluate("propose('fresh-rev','FRESH MARKDOWN')")
    plan.get_by_role("button",name="新开上下文执行").click()
    page.wait_for_function("calls.some(c=>c[0]==='send'&&c[3]?.revision==='fresh-rev')")
    fresh=page.evaluate("calls.find(c=>c[3]?.revision==='fresh-rev')")
    assert fresh[1]=="chat-fresh" and "FRESH MARKDOWN" in fresh[2] and fresh[3]["source_session_id"]=="chat-collab"
    assert not errors,errors
    browser.close()
    print("PASS Aureole question completeness and exact source revision execution in same/fresh session")

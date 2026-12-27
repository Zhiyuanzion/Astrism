"""Offline browser fixture for final pointer-capture release and width persistence."""
from pathlib import Path
from urllib.parse import urlparse
from shutil import which
import os
from playwright.sync_api import sync_playwright

src = Path(__file__).resolve().parents[1] / "src"
with sync_playwright() as p:
    browser = p.chromium.launch(executable_path=os.environ.get("CHROMIUM_PATH") or which("chromium"), args=["--disable-gpu"])
    ctx=browser.new_context(offline=True,service_workers="block",viewport={"width":1200,"height":700})
    page=ctx.new_page()
    unexpected=[]
    def serve(route):
        u = urlparse(route.request.url)
        if u.hostname != "fixture.test":
            unexpected.append(route.request.url)
            return route.abort()
        if u.path == "/":
            return route.fulfill(content_type="text/html", body='<style>.herdr-layout{width:1100px;display:flex}.harness-sidebar{position:relative;width:var(--library-width,248px);height:500px}#library-grip{position:absolute;right:0;top:0;width:12px;height:200px;background:#ccc;touch-action:none}</style><main id="root"></main>')
        f = (src / u.path.lstrip("/")).resolve()
        if not f.is_relative_to(src) or f.suffix != ".js" or not f.is_file():
            unexpected.append(route.request.url)
            return route.abort()
        route.fulfill(path=f, content_type="text/javascript")
    page.route("**/*", serve)
    page.goto("http://fixture.test/")
    page.evaluate("""async () => {
      const {createLibrary}=await import('/scripts/views/chat-library.js');
      const {installLibrary}=await import('/scripts/views/library-actions.js');
      const root=document.querySelector('#root');let saved=null;
      const storage={getItem(){return saved},setItem(k,v){saved=v}};
      window.mount=(w=1100)=>{
        root.innerHTML='<div class="herdr-layout" style="width:'+w+'px"><aside class="harness-sidebar"><div class="folder-section-head"><span></span><button id="btn-toggle-folders">toggle</button></div><div id="herdr-session-list"></div></aside><div class="harness-topbar"></div></div>';
        window.lib=createLibrary(storage);installLibrary({lib,container:root,ctxMenu:{},rows:()=>[],folders:()=>[],selected:()=>null,open(){},refresh(){},rename(){},remove(){},onArchive(){},openNew(){},addFolder(){},currentPath:()=>"",controls:{},isVisible:()=>true,expand(){},settings(){},effort(){},fork(){},reference(){}});
      };
      mount();
      const nativeRAF=window.requestAnimationFrame,nativeCancel=window.cancelAnimationFrame;
      let queued=new Map(),seq=100000;
      window.defer=()=>{window.requestAnimationFrame=fn=>{const id=++seq;queued.set(id,fn);return id};window.cancelAnimationFrame=id=>queued.delete(id)};
      window.resume=()=>{window.requestAnimationFrame=nativeRAF;window.cancelAnimationFrame=nativeCancel};
      window.queued=()=>queued.size;
      window.flush=()=>{for(const [id,f] of queued){queued.delete(id);f(performance.now())}};
      window.width=()=>lib.prefs.width;
      window.savedWidth=()=>JSON.parse(saved).width;
      window.visibleWidth=()=>document.querySelector('.herdr-layout').style.getPropertyValue('--library-width');
      window.origin=()=>document.querySelector('.harness-sidebar').getBoundingClientRect().left;
      window.lastPointerId=0;
      root.addEventListener('pointerdown',e=>lastPointerId=e.pointerId);
    }""")
    def drag(xs,release=False,flush=False):
        grip=page.locator("#library-grip")
        box=grip.bounding_box()
        origin=page.evaluate("origin()")
        page.mouse.move(box["x"]+5,box["y"]+10)
        page.mouse.down()
        page.evaluate("defer()")
        for x in xs:
            page.mouse.move(origin+x,box["y"]+10)
        if flush:
            page.evaluate("flush()")
        if release:
            page.evaluate("document.querySelector('#library-grip').releasePointerCapture(lastPointerId)")
        page.mouse.up()
        page.wait_for_function("!document.querySelector('.herdr-layout').classList.contains('is-sizing')")
        page.evaluate("resume()")
        assert page.evaluate("queued()")==0
    drag([310,420])
    assert page.evaluate("width()")==420, page.evaluate("width()")
    assert page.evaluate("savedWidth()")==420
    drag([500,650],release=True)
    assert page.evaluate("savedWidth()")==650
    drag([400],flush=True)
    assert page.evaluate("savedWidth()")==400
    drag([])
    assert page.evaluate("savedWidth()")==400
    page.evaluate("mount()")
    assert page.evaluate("visibleWidth()")=="400px"
    page.evaluate("mount(600)")
    assert page.evaluate("visibleWidth()")=="240px"
    assert page.evaluate("width()")==400
    page.evaluate("mount()")
    assert page.evaluate("visibleWidth()")=="400px"
    grip=page.locator("#library-grip")
    grip.press("End")
    assert page.evaluate("savedWidth()")==720
    grip.press("Home")
    assert page.evaluate("savedWidth()")==180
    grip.press("Enter")
    assert page.evaluate("savedWidth()")==0
    assert page.evaluate("visibleWidth()")==""
    assert not unexpected and not ctx.cookies()
    browser.close()
print("PASS real pointer release, explicit lost capture, deferred frame, prior flush, no move, remount and keyboard")

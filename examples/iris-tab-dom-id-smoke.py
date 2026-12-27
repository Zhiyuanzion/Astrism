"""Offline browser regression for distinct ARIA IDs across reusable Iris tab groups."""
from pathlib import Path
from urllib.parse import urlparse
from playwright.sync_api import sync_playwright

src = Path(__file__).resolve().parents[1] / "src"
with sync_playwright() as pw:
    browser = pw.chromium.launch(args=["--disable-gpu"])
    ctx = browser.new_context(offline=True, service_workers="block")
    page = ctx.new_page()
    unexpected = []
    def serve(route):
        url = urlparse(route.request.url)
        if url.hostname != "fixture.test":
            unexpected.append(route.request.url)
            return route.abort()
        if url.path == "/":
            return route.fulfill(content_type="text/html", body='<main id="root"></main>')
        f = (src / url.path.lstrip("/")).resolve()
        if not f.is_relative_to(src) or f.suffix != ".js" or not f.is_file():
            unexpected.append(route.request.url)
            return route.abort()
        route.fulfill(path=f, content_type="text/javascript")
    page.route("**/*", serve)
    page.goto("http://fixture.test/")
    page.evaluate("""async()=>{
      const {compileJsonSpec}=await import('/plugins/iris/compiler.js');
      const {renderAstRoot}=await import('/plugins/iris/renderer.js');
      const {hydrateRoot}=await import('/plugins/iris/runtime.js');
      const group=(id,title,children=[])=>({type:'tabs',id,title,tabs:[
        {id:'overview',title:'Overview',body:'<img src=x onerror=alert(1)>'+title,children},
        {id:'details',title:'Details',body:'details '+title}
      ]});
      const specs=[group('first','First'),group('second','Second'),group('outer','Outer',[group('inner','Inner')])];
      const root=document.querySelector('#root');let dispose;
      window.mount=()=>{
        dispose?.();
        root.innerHTML=renderAstRoot(compileJsonSpec(JSON.stringify(specs)),{sessionId:'fixture-user',widgetId:'fixture-tabs'});
        dispose=hydrateRoot(root.querySelector('.iris-root'));
      };
      window.snapshot=()=>[...root.querySelectorAll('[data-iris-tabs]')].map(g=>[g.dataset.irisTabs,[...g.querySelectorAll(':scope > .iris-tablist > [data-iris-tab-btn]')].find(b=>b.getAttribute('aria-selected')==='true')?.dataset.irisTabBtn]);
      window.checkLinks=()=>{
        const ids=[...root.querySelectorAll('[id]')].map(el=>el.id);
        if(ids.length!==new Set(ids).size)return 'duplicate';
        for(const tab of root.querySelectorAll('[role=tab]')){
          const panel=document.getElementById(tab.getAttribute('aria-controls'));
          if(!panel||panel.getAttribute('aria-labelledby')!==tab.id||panel.closest('[data-iris-tabs]')!==tab.closest('[data-iris-tabs]'))return 'invalid';
        }
        return 'ok';
      };
      mount();
    }""")
    assert page.evaluate("checkLinks()") == "ok", page.evaluate("checkLinks()")
    def state():
        return dict(page.evaluate("snapshot()"))
    def tab(group, name):
        return page.locator(f'[data-iris-tabs="{group}"] > .iris-tablist > [data-iris-tab-btn="{name}"]')
    assert state() == {"first":"overview","second":"overview","outer":"overview","inner":"overview"}
    assert page.locator("#root img").count() == 0
    assert "<img src=x onerror=alert(1)>" in page.locator('[data-iris-tabs="first"]').inner_text()
    tab("second","details").click()
    assert state() == {"first":"overview","second":"details","outer":"overview","inner":"overview"}
    tab("inner","overview").focus()
    page.keyboard.press("ArrowRight")
    assert state()["inner"] == "details" and state()["outer"] == "overview"
    assert page.evaluate("document.activeElement.dataset.irisTabBtn") == "details"
    tab("outer","details").click()
    assert state()["outer"] == "details" and state()["inner"] == "details"
    tab("outer","overview").click()
    assert page.locator('[data-iris-tabs="inner"] > .iris-tabpanels > [data-iris-tab-panel="details"]').is_visible()
    page.evaluate("mount()")
    assert page.evaluate("checkLinks()") == "ok"
    assert state() == {"first":"overview","second":"details","outer":"overview","inner":"details"}
    assert tab("second","details").get_attribute("tabindex") == "0"
    assert tab("second","overview").get_attribute("tabindex") == "-1"
    assert not unexpected and not ctx.cookies()
    browser.close()
print("PASS distinct tab DOM IDs, reciprocal ARIA, nested click/keyboard, persistence, escaping")

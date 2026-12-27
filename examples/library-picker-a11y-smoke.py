"""Offline accessibility regression: project picker announces keyboard highlight."""
from pathlib import Path
from urllib.parse import urlparse
from playwright.sync_api import sync_playwright
src=Path(__file__).resolve().parents[1]/"src"
with sync_playwright() as p:
    browser=p.chromium.launch(args=["--disable-gpu"])
    ctx=browser.new_context(offline=True,service_workers="block")
    page=ctx.new_page()
    unexpected=[]
    def serve(route):
        u=urlparse(route.request.url)
        if u.hostname!="fixture.test":
            unexpected.append(route.request.url)
            return route.abort()
        if u.path=="/":
            return route.fulfill(content_type="text/html",body='<link rel="stylesheet" href="/styles/herdr-library.css"><main id="panel"></main>')
        f=(src/u.path.lstrip("/")).resolve()
        if not f.is_relative_to(src) or f.suffix not in (".js",".css") or not f.is_file():
            unexpected.append(route.request.url)
            return route.abort()
        route.fulfill(path=f,content_type="text/css" if f.suffix==".css" else "text/javascript")
    page.route("**/*",serve)
    page.goto("http://fixture.test/")
    page.evaluate("""async () => {
      const {libraryDialogs}=await import('/scripts/views/library-dialogs.js');
      window.calls=[];
      const dialogs=libraryDialogs(document.querySelector('#panel'));
      window.showPicker=()=>dialogs.projects([{id:'a',name:'Alpha',path:'/fixture/a'},{id:'b',name:'Beta',path:'/fixture/b'},{id:'c',name:'Beta',path:'/fixture/c'}],[],f=>calls.push(['open',f.id]),id=>calls.push(['new',id]),()=>calls.push(['add']));
      showPicker();
    }""")
    field=page.locator("dialog input")
    def current(index,path):
        assert field.evaluate("(el)=>document.activeElement===el")
        assert page.locator(".library-projects .is-current").count()==1
        assert page.locator(".library-projects [aria-current='true']").count()==1
        assert page.locator(".library-projects [aria-current='true']").get_attribute("data-project")==str(index)
        assert path in page.get_by_role("status").inner_text()
    assert page.get_by_role("status").evaluate("e=>getComputedStyle(e).clipPath") == "inset(50%)"
    current(0,"/fixture/a")
    field.press("ArrowDown");current(1,"/fixture/b")
    field.press("ArrowDown");current(2,"/fixture/c")
    field.press("ArrowDown");current(0,"/fixture/a")
    field.fill("Beta");current(0,"/fixture/b")
    field.press("ArrowDown");current(1,"/fixture/c")
    field.press("Shift+Enter")
    assert page.evaluate("calls")==[["new","c"]]
    page.evaluate("showPicker()")
    field.fill("no match")
    assert page.locator(".library-projects [aria-current='true']").count()==0
    assert page.get_by_role("status").inner_text()
    field.press("Enter")
    assert page.evaluate("calls")==[["new","c"]]
    field.fill("Alpha");current(0,"/fixture/a")
    field.press("Enter")
    assert page.evaluate("calls")==[["new","c"],["open","a"]]
    assert not unexpected and not ctx.cookies()
    browser.close()
print("PASS accessible current project and live status through arrow/filter/wrap/empty and Enter")

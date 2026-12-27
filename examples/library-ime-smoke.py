"""Offline regression for IME key events in the library picker."""
from pathlib import Path
from urllib.parse import urlparse
from playwright.sync_api import sync_playwright

src = Path(__file__).resolve().parents[1] / "src"
with sync_playwright() as p:
    browser = p.chromium.launch(args=["--disable-gpu"])
    page = browser.new_page()
    def serve(route):
        u = urlparse(route.request.url)
        if u.hostname != "fixture.test":
            return route.abort()
        if u.path == "/":
            return route.fulfill(content_type="text/html", body='<main id="panel"></main>')
        f = (src / u.path.lstrip("/")).resolve()
        if not f.is_relative_to(src) or f.suffix != ".js" or not f.is_file():
            return route.abort()
        route.fulfill(path=f, content_type="text/javascript")
    page.route("**/*", serve)
    page.goto("http://fixture.test/")
    page.evaluate("""async () => {
      const {libraryDialogs}=await import('/scripts/views/library-dialogs.js');
      window.calls=[];
      window.dialogs=libraryDialogs(document.querySelector('#panel'));
      window.showProjects=()=>dialogs.projects([{id:'a',name:'Alpha',path:'/fixture/a'},{id:'b',name:'Beta',path:'/fixture/b'}],[],f=>calls.push(['open',f.id]),id=>calls.push(['new',id]),()=>calls.push(['add']));
      window.ime=(key,composing=false,code=229,shiftKey=false)=>document.querySelector('dialog input').dispatchEvent(new KeyboardEvent('keydown',{key,keyCode:code,isComposing:composing,shiftKey,bubbles:true,cancelable:true}));
      showProjects();
    }""")
    # WebKit/WebView and some IME commit paths emit keyCode 229 despite
    # isComposing being false. Keep picker actions separate from composition.
    for key in ["ArrowDown", "ArrowUp", "Enter", "Escape"]:
        assert page.evaluate("(key)=>ime(key)",key), f"{key} was intercepted"
        assert page.locator("dialog[open]").count() == 1, f"{key} closed the picker"
        assert page.evaluate("calls") == []
        assert page.locator(".library-projects .is-current").inner_text().startswith("Alpha")
    assert page.evaluate("ime('Enter',false,229,true)")
    assert page.evaluate("ime('Enter',true,13)")
    page.keyboard.press("ArrowDown")
    assert page.locator(".library-projects .is-current").inner_text().startswith("Beta")
    page.keyboard.press("Enter")
    assert page.evaluate("calls") == [["open","b"]]
    assert page.locator("dialog[open]").count() == 0

    page.evaluate("""() => {
      dialogs.archive(()=>[{archived:1,index:'fixture',session:{title:'Fixture',cwd:'/fixture'}}],()=>calls.push(['restore']));
    }""")
    assert page.evaluate("ime('Escape')")
    assert page.locator("dialog[open]").count() == 1
    page.keyboard.press("Escape")
    assert page.locator("dialog[open]").count() == 0
    browser.close()
print("PASS composition keys ignored; normal picker and archive shortcuts work")

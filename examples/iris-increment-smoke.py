"""Offline synthetic numeric widget bounds/precision regression."""
from pathlib import Path
from urllib.parse import urlparse
from playwright.sync_api import sync_playwright

src = Path(__file__).resolve().parents[1] / "src"
with sync_playwright() as pw:
    browser = pw.chromium.launch(args=["--disable-gpu"])
    page = browser.new_page()
    def serve(route):
        url = urlparse(route.request.url)
        if url.hostname != "fixture.test":
            return route.abort()
        if url.path == "/":
            return route.fulfill(content_type="text/html", body='<main id="root"></main>')
        file = (src / url.path.lstrip("/")).resolve()
        if not file.is_relative_to(src) or file.suffix != ".js" or not file.is_file():
            return route.abort()
        route.fulfill(path=file, content_type="text/javascript")
    page.route("**/*", serve)
    page.goto("http://fixture.test/")
    page.evaluate("""async () => {
      const {compileUiBlock}=await import('/plugins/iris/compiler.js');
      const {renderAstRoot}=await import('/plugins/iris/renderer.js');
      const {hydrateRoot}=await import('/plugins/iris/runtime.js');
      window.calls=[];window.state={};let dispose;
      window.mount=(value,step,min,max)=>{
        dispose?.();
        const attrs=(min===null?'':' min="'+min+'"')+(max===null?'':' max="'+max+'"');
        const spec='<ui-card><ui-form id="fixture"><ui-input type="number" name="n" value="'+value+'"'+attrs+'/><ui-button action="increment" label="increment" target="n" step="'+step+'"/></ui-form></ui-card>';
        const c=document.querySelector('#root');
        c.innerHTML=renderAstRoot(compileUiBlock(spec));
        dispose=hydrateRoot(c.querySelector('.iris-root'),{onStateChange:s=>state=s,onAction:info=>calls.push(info)});
      };
    }""")
    cases=[
      (0,0.0001,None,None,0.0001),
      (0.0001,0.00015,None,0.00025,0.00025),
      (0.00025,-0.0002,0.00015,None,0.00015),
      (1e308,1e307,None,None,1.1e308),
      (1e308,1e308,None,None,1e308),
      (0.1,0.2,None,None,0.3),
      (0,1,0,0.0009,0.0009),
      (1,-2,0.0001,None,0.0001),
    ]
    for base,step,lo,hi,expected in cases:
        page.evaluate("args=>mount(...args)",[base,step,lo,hi])
        page.locator('[data-iris-action="increment"]').click()
        actual=page.evaluate("state.n")
        assert actual==expected,(base,step,lo,hi,expected,actual)
        assert float(page.locator('[data-iris-input="n"]').input_value())==expected
        assert page.evaluate("calls.at(-1).dispatch") is False
    browser.close()
print("PASS local widget precise increment, bounds, overflow and no dispatch")

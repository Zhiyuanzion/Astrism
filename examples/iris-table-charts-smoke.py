"""Offline regression for a sortable table sharing one Iris root with two charts."""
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
        const {compileJsonSpec} = await import('/plugins/iris/compiler.js');
        const {renderAstRoot} = await import('/plugins/iris/renderer.js');
        const {hydrateRoot} = await import('/plugins/iris/runtime.js');

        const specs = [
          {type:"table",columns:["value"],rows:[["10"],["15a"],["2"]],sortable:true},
          {type:"chart",chartType:"bar",data:[-4,2,7]},
          {type:"chart",chartType:"sparkline",data:[-1e308,1e308,0]}
        ];
        document.querySelector("#root").innerHTML=renderAstRoot(compileJsonSpec(JSON.stringify(specs)));
        hydrateRoot(document.querySelector(".iris-root"));
        window.geometry=async()=>{
          await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
          const elements=[...document.querySelectorAll(".iris-root .iris-bar,.iris-root .iris-spark-line,.iris-root .iris-spark-dot,.iris-root .iris-chart-axis")];
          return elements.map(e=>{
            const {x,y,width,height}=e.getBoundingClientRect();
            return [e.outerHTML,x,y,width,height];
          });
        };
    }""")
    assert page.locator(".iris-root").count()==1
    for selector,count in [(".iris-bar",3),(".iris-spark-line",1),(".iris-spark-dot",3)]:
        assert page.locator(selector).count()==count
        for node in page.locator(selector).all():
            assert node.is_visible()
    baseline=page.evaluate("geometry()")
    assert len(baseline)>=7 and "NaN" not in str(baseline) and "Infinity" not in str(baseline)
    print("geometry",baseline)
    header=page.locator("th[data-iris-sort-col]")
    for key,order in [(None,["10","15a","2"]),("click",["2","10","15a"]),("Enter",["15a","10","2"]),("Space",["10","15a","2"])]:
        if key=="click":
            header.click()
        elif key:
            header.press(key)
        assert page.locator("tbody tr td:first-child").all_text_contents()==order
        assert page.evaluate("geometry()")==baseline, key
        print("PASS",key,order,"geometry unchanged")
    browser.close()

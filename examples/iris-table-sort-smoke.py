"""Offline test of deterministic Iris table sorting with mixed cell types."""
from pathlib import Path
from urllib.parse import urlparse
from itertools import permutations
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
        let dispose;
        window.mount = (values) => {
            dispose?.();
            const container = document.querySelector('#root');
            container.innerHTML = renderAstRoot(compileJsonSpec(JSON.stringify({
                type:'table', columns:['value'], rows:values.map(v=>[v]), sortable:true, filterable:true
            })));
            dispose = hydrateRoot(container.querySelector('.iris-root'));
        };
        window.order = () => [...document.querySelectorAll('tbody tr')].map(r=>r.cells[0].textContent);
    }""")
    for values in permutations(["2", "10", "15a"]):
        page.evaluate("values=>mount(values)", list(values))
        header = page.locator("th[data-iris-sort-col]")
        header.click()
        assert page.evaluate("order()") == ["2", "10", "15a"], (values, page.evaluate("order()"))
        assert header.get_attribute("aria-sort") == "ascending"
        header.focus()
        page.keyboard.press("Enter")
        assert page.evaluate("order()") == ["15a", "10", "2"], (values, page.evaluate("order()"))
        page.keyboard.press("Space")
        assert page.evaluate("order()") == list(values), (values, page.evaluate("order()"))
    page.evaluate("()=>mount(['1.5','-2','10','abc','0','-1.25'])")
    page.locator("th[data-iris-sort-col]").click()
    assert page.evaluate("order()") == ["-2", "-1.25", "0", "1.5", "10", "abc"]
    page.locator("[data-iris-table-filter]").fill("abc")
    assert page.locator("tbody tr:not([hidden])").count() == 1
    assert page.locator("tbody tr:not([hidden])").inner_text() == "abc"
    browser.close()
print("PASS all mixed-type permutations, asc/desc/reset, negative decimals, filter")

"""Offline regression test for stacked confirmation dialogs using Playwright."""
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
            return route.fulfill(content_type="text/html", body='<button id="opener">Open</button>')
        f = (src / u.path.lstrip("/")).resolve()
        if not f.is_relative_to(src) or f.suffix != ".js" or not f.is_file():
            return route.abort()
        route.fulfill(path=f, content_type="text/javascript")
    page.route("**/*", serve)
    page.goto("http://fixture.test/")
    page.evaluate("""async () => {
      const {showConfirmDialog}=await import('/scripts/ui-utils.js');
      window.results=[];
      document.querySelector('#opener').focus();
      showConfirmDialog({title:'first',danger:true}).then(x=>results.push(['first',x]));
      showConfirmDialog({title:'second',danger:true}).then(x=>results.push(['second',x]));
    }""")
    page.keyboard.press("Tab")
    focus = page.evaluate("document.activeElement.closest('dialog').querySelector('h3').textContent")
    assert focus == "second", f"focus escaped top dialog: {focus}"
    page.keyboard.press("Escape")
    page.wait_for_function("results.length > 0")
    observed = page.evaluate("({results,visible:[...document.querySelectorAll('dialog[open] h3')].map(x=>x.textContent),focused:document.activeElement.closest('dialog')?.querySelector('h3')?.textContent})")
    assert observed == {"results":[["second",False]],"visible":["first"],"focused":"first"}, observed
    page.keyboard.press("Escape")
    page.wait_for_function("results.length === 2")
    assert page.evaluate("results") == [["second",False],["first",False]]
    assert page.evaluate("document.activeElement.id") == "opener"
    page.evaluate("""async () => {
      const {showConfirmDialog}=await import('/scripts/ui-utils.js');
      window.results=[];
      showConfirmDialog({title:'first',danger:true}).then(x=>results.push(['first',x]));
      showConfirmDialog({title:'second',danger:true}).then(x=>results.push(['second',x]));
    }""")
    assert page.locator('dialog[open]').count() == 2
    assert page.evaluate("document.activeElement.classList.contains('hub-confirm-cancel')")
    page.keyboard.press('Tab')
    assert page.evaluate("document.activeElement.classList.contains('hub-confirm-ok')")
    page.keyboard.press('Shift+Tab')
    assert page.evaluate("document.activeElement.classList.contains('hub-confirm-cancel')")
    page.keyboard.press('Shift+Tab')
    assert page.evaluate("document.activeElement.classList.contains('hub-confirm-ok')")
    page.keyboard.press('Enter')
    page.wait_for_function('results.length === 1')
    assert page.evaluate('results') == [['second',True]]
    assert page.locator('dialog[open]').count() == 1
    page.keyboard.press('Enter')
    page.wait_for_function('results.length === 2')
    assert page.evaluate('results') == [['second',True],['first',False]]
    assert page.evaluate("document.activeElement.id") == 'opener'
    browser.close()
print("PASS stacked dialog keyboard and return focus")

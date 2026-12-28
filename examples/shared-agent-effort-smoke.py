"""Shared effort picker smoke with ordinary and embedded-variant catalogs."""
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
    browser = pw.chromium.launch(executable_path=os.environ.get("CHROMIUM_PATH") or which("chromium"), args=["--disable-gpu"])
    page = browser.new_page(viewport={"width": 1240, "height": 900})
    page.route("**/*", serve)
    page.goto("http://fixture.test/fixture")
    page.evaluate("""async () => {
      const m = await import("/scripts/views/herdr-models.js");
      const host = document.querySelector("#app");
      host.innerHTML = '<div id="picker" style="position:absolute;left:300px;bottom:120px"></div>';
      window.changes = [];
      window.mount = (agent, models, model, thinking, embedded = false) => {
        m.AGENT_CATALOG_CACHE.set(m.catalogKey(agent), {models, source:"fixture", thinkingEmbedded:embedded});
        m.mountModelThinkingPopover(document.querySelector("#picker"), {
          agent, options:m.catalogModelOptions(agent), currentModel:model, currentThinking:thinking,
          onChange:(model, thinking)=>changes.push([model, thinking]),
        });
      };
      mount("codex", [{id:"codex-model",label:"Codex",thinking:["low","high","xhigh","max","minimal","off"]}], "codex-model", "low");
    }""")
    trigger = page.locator("[data-mtp-trigger]")
    trigger.click()
    orbit = page.locator(".aureole-effort")
    expect(orbit).to_be_visible()
    expect(orbit.locator("[data-hypernova-toggle]")).to_have_count(0)
    expect(orbit.locator("[data-orbit-index='1']")).to_be_hidden()
    expect(orbit.locator("[data-orbit-index='0']")).to_have_attribute("aria-checked", "true")
    orbit.locator("[data-orbit-index='0']").focus()
    page.keyboard.press("ArrowRight")
    expect(orbit.locator("[data-orbit-index='2']")).to_have_attribute("aria-checked", "true")
    assert page.evaluate("changes.at(-1)") == ["codex-model", "high"]
    orbit.locator("[data-extra-effort]").select_option("minimal")
    assert page.evaluate("changes.at(-1)") == ["codex-model", "minimal"]
    orbit.locator("[data-orbit-default]").click()
    assert page.evaluate("changes.at(-1)") == ["codex-model", None]
    page.evaluate("""mount("antigravity", [
        {id:"variant-low", label:"Gemini (Low)"},
        {id:"variant-high", label:"Gemini (High)"}
      ], "variant-low", null, true)""")
    trigger.click()
    expect(orbit.locator("[data-orbit-index='0']")).to_have_attribute("aria-checked", "true")
    expect(orbit.locator("[data-hypernova-toggle]")).to_have_count(0)
    orbit.locator("[data-orbit-index='2']").click()
    assert page.evaluate("changes.at(-1)") == ["variant-high", None]
    expect(orbit.locator("[data-orbit-index='2']")).to_have_attribute("aria-checked", "true")
    browser.close()
    print("PASS: shared ordinary slider, supported stops, exact embedded model ID, model-specific levels, reset, no Hypernova switch.")

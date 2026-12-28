"""Offline interaction checks. Run with python -B examples/rendering/smoke.py."""
from benchmark import HERE, SRC, launch, open_page, sync_playwright


with sync_playwright() as pw:
    browser = launch(pw)
    for scene in ["herdr", "stella", "swarm", "snapshot"]:
        page, errors = open_page(browser, SRC, scene, 40)
        try:
            page.evaluate((HERE / "checks.js").read_text("utf-8"), scene)
            assert not errors, errors
            print(f"PASS {scene}")
        finally:
            page.close()
    browser.close()

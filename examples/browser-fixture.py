"""Execute a Node-authored offline browser fixture with Playwright."""
import json
import os
from pathlib import Path
import sys
from urllib.parse import unquote, urlparse

from playwright.sync_api import sync_playwright

HOST = "fixture.test"
TIMEOUT_MS = 30_000


def run(root, html):
    src = (Path(root) / "src").resolve()
    if not src.is_dir():
        raise ValueError(f"Missing fixture source directory: {src}")

    def serve(route):
        url = urlparse(route.request.url)
        if url.hostname != HOST or url.scheme != "http":
            return route.abort()
        path = unquote(url.path)
        if path == "/":
            return route.fulfill(body=html, content_type="text/html; charset=utf-8")
        if not path.startswith("/src/"):
            return route.abort()
        file = (src / path.removeprefix("/src/")).resolve()
        if not file.is_relative_to(src) or not file.is_file() or file.suffix != ".js":
            return route.abort()
        return route.fulfill(path=file, content_type="text/javascript; charset=utf-8")

    with sync_playwright() as pw:
        # Use Playwright's managed headless Chromium by default. CHROME_PATH
        # remains an opt-in override for local test runs.
        browser = pw.chromium.launch(
            executable_path=os.environ.get("CHROME_PATH") or None,
            args=["--disable-gpu"],
        )
        try:
            page = browser.new_page()
            page.set_default_timeout(TIMEOUT_MS)
            page.route("**/*", serve)
            errors = []
            page.on("pageerror", lambda exc: errors.append(str(exc)))
            page.goto(f"http://{HOST}/", wait_until="domcontentloaded")
            try:
                page.wait_for_function(
                    """() => /^(PASS|FAIL)\\b/.test(
                        document.querySelector('#result')?.textContent || '')""",
                    timeout=TIMEOUT_MS,
                )
            except Exception:
                if errors:
                    print("Browser errors: " + " | ".join(errors), file=sys.stderr)
                raise
            result = page.locator("#result").text_content() or ""
            print(result, flush=True)
            if not result.startswith("PASS"):
                raise AssertionError(result)
        finally:
            browser.close()


if __name__ == "__main__":
    payload = json.load(sys.stdin)
    run(payload["root"], payload["html"])

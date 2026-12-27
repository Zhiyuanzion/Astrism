"""Run the repository's offline frontend regressions in one command.

Full suite: python scripts/test-ui.py
Without Chromium/Playwright: python scripts/test-ui.py --unit-only
"""
import argparse
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
EXAMPLES = ROOT / "examples"
UNIT_SMOKES = {
    "iris-signed-chart-smoke.mjs",
    "iris-sparkline-range-smoke.mjs",
    "library-width-smoke.mjs",
    "native-agent-smoke.mjs",
    "stella-scoped-context-smoke.mjs",
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--unit-only", action="store_true")
    options = parser.parse_args()
    env = os.environ.copy()
    if not options.unit_only:
        from playwright.sync_api import sync_playwright

        with sync_playwright() as pw:
            # Playwright installs the real browser binary; reuse it for the
            # standalone Node browser fixtures and the review panel.
            browser_path = pw.chromium.executable_path
        env.setdefault("CHROME_PATH", browser_path)
        env.setdefault("CHROMIUM_PATH", browser_path)
        if not Path(env["CHROME_PATH"]).is_file():
            parser.error("Chromium missing. Run python -m playwright install chromium.")

    cases = []
    for path in sorted(EXAMPLES.glob("*-smoke.*")):
        if path.suffix not in {".py", ".mjs"}:
            continue
        if options.unit_only and path.name not in UNIT_SMOKES:
            continue
        cases.append((path.name, [sys.executable if path.suffix == ".py" else "node", str(path)]))
    cases.append(("stella-doc-draft-vm.mjs", [
        "node", "--experimental-vm-modules", str(EXAMPLES / "stella-doc-draft-vm.mjs"),
        str(ROOT / "src/scripts/views/stella-drawer.js"),
    ]))

    failures = []
    for name, cmd in cases:
        print(f"\n=== {name} ===", flush=True)
        try:
            subprocess.run(cmd, cwd=ROOT, env=env, check=True, timeout=120)
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired, OSError) as exc:
            print(f"FAIL {name}: {exc}", file=sys.stderr)
            failures.append(name)
    print(f"\n{len(cases) - len(failures)}/{len(cases)} frontend scripts passed."
          + (f" Failed: {', '.join(failures)}" if failures else ""), flush=True)
    return bool(failures)


if __name__ == "__main__":
    sys.exit(main())

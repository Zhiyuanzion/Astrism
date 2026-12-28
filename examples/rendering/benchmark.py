"""Offline renderer benchmark. Run python examples/rendering/benchmark.py --help."""
import argparse
import json
import mimetypes
import os
from pathlib import Path
from statistics import median
from urllib.parse import urlparse

from playwright.sync_api import sync_playwright

HERE = Path(__file__).resolve().parent
SRC = HERE.parents[1] / "src"
SCENES = ["stella", "swarm", "herdr", "activity", "delegate", "snapshot", "galaxia", "scroll"]


def launch(pw):
    return pw.chromium.launch(executable_path=os.getenv("CHROMIUM_PATH"), headless=True)


def open_page(browser, src, scene, history):
    def route(request):
        url = urlparse(request.request.url)
        if url.hostname != "fixture.test":
            return request.abort()
        if url.path == "/fixture.js":
            return request.fulfill(path=HERE / "fixture.js", content_type="text/javascript")
        path = (src / url.path.lstrip("/")).resolve()
        if not path.is_relative_to(src) or not path.is_file():
            return request.abort()
        if url.path == "/index.html" and scene:
            # Use the real shell and stylesheet order. Avoid background polls/onboarding.
            html = path.read_text("utf-8").replace('<script type="module" src="scripts/main.js"></script>', '')
            return request.fulfill(body=html, content_type="text/html;charset=utf-8")
        mime = "text/javascript" if path.suffix == ".js" else mimetypes.guess_type(str(path))[0]
        return request.fulfill(path=path, content_type=mime or "application/octet-stream")

    page = browser.new_page(viewport={"width": 1440, "height": 960}, reduced_motion="reduce")
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.route("**/*", route)
    page.add_init_script("localStorage.setItem('astrism.onboardingDone','1')")
    page.goto("https://fixture.test/index.html")
    if scene:
        page.evaluate("""async ([scene, n]) => {
            const {openFixture} = await import("/fixture.js");
            window.fixture = await openFixture(scene, n);
        }""", [scene, history])
    return page, errors


def metrics(session):
    return {m["name"]: m["value"] for m in session.send("Performance.getMetrics")["metrics"]}


def cpu(browser_session):
    info = browser_session.send("SystemInfo.getProcessInfo")["processInfo"]
    return {p["id"]: p["cpuTime"] for p in info if p["type"] == "renderer"}


def sample(browser, src, scene, args):
    page, errors = open_page(browser, src, scene, args.history)
    session = page.context.new_cdp_session(page)
    system = browser.new_browser_cdp_session()
    session.send("Performance.enable")
    session.send("HeapProfiler.collectGarbage")
    before = metrics(session)
    times = cpu(system)
    paint = []
    done = []

    def trace(data):
        for event in data["value"]:
            if event["name"] == "Paint" and event["ph"] == "X":
                paint.append((event["ts"], event["ts"] + event["dur"]))

    session.on("Tracing.dataCollected", trace)
    session.on("Tracing.tracingComplete", lambda event: done.append(event))
    session.send("Tracing.start", {"categories": "devtools.timeline"})
    run = page.evaluate("([n, burst]) => fixture.run(n, burst)", [args.frames, args.burst])
    after = metrics(session)
    end_times = cpu(system)
    session.send("Tracing.end")
    for _ in range(100):
        if done:
            break
        page.wait_for_timeout(50)
    if not done or done[0].get("dataLossOccurred"):
        raise RuntimeError("Incomplete CDP trace")
    session.send("HeapProfiler.collectGarbage")
    retained = metrics(session)
    # Union nested Paint slices. This measures main-thread paint recording, not GPU raster.
    end = paint_us = 0
    for start, stop in sorted(paint):
        paint_us += max(0, stop - max(start, end))
        end = max(end, stop)
    for key in ("ScriptDuration", "LayoutDuration", "RecalcStyleDuration", "TaskDuration"):
        run[key] = (after[key] - before[key]) * 1000
    run.update(
        layouts=after["LayoutCount"] - before["LayoutCount"],
        paint=paint_us / 1000, paints=len(paint),
        cpuMs=1000 * sum(end_times[i] - times[i] for i in times.keys() & end_times.keys()),
        heapMiB=retained["JSHeapUsedSize"] / 2**20,
        heapDeltaMiB=(retained["JSHeapUsedSize"] - before["JSHeapUsedSize"]) / 2**20,
        nodes=retained["Nodes"],
    )
    system.detach()
    page.close()
    if errors:
        raise RuntimeError(errors)
    return {k: round(v, 3) if isinstance(v, float) else v for k, v in run.items()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--src", type=Path, default=SRC, help="Candidate src directory")
    parser.add_argument("--base", type=Path, help="Alternate with this baseline src directory")
    parser.add_argument("--scenes", nargs="+", choices=SCENES, default=SCENES)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--frames", type=int, default=24)
    parser.add_argument("--burst", type=int, default=4)
    parser.add_argument("--history", type=int, default=160)
    args = parser.parse_args()
    if min(args.runs, args.history, args.frames, args.burst) < 1:
        parser.error("runs, history, frames and burst must be positive")
    cases = {"candidate": args.src.resolve()}
    if args.base:
        cases = {"base": args.base.resolve(), **cases}
    with sync_playwright() as pw:
        browser = launch(pw)
        print(json.dumps({"browser": browser.version, **vars(args)}, default=str), flush=True)
        for scene in args.scenes:
            rows = {name: [] for name in cases}
            for i in range(args.runs):
                for name in list(cases)[::(-1 if i % 2 else 1)]:
                    result = sample(browser, cases[name], scene, args)
                    rows[name].append(result)
                    print(json.dumps(dict(scene=scene, case=name, run=i + 1, **result)), flush=True)
            for name, samples in rows.items():
                summary = {k: median(row[k] for row in samples) for k, v in samples[0].items()
                           if type(v) in (int, float)}
                print(json.dumps(dict(scene=scene, case=name, median=summary)), flush=True)
        browser.close()


if __name__ == "__main__":
    main()

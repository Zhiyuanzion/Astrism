// Run the unchanged HTML assertions in the same Playwright Chromium driver as
// the Python smoke tests, rather than waiting for a detached Chrome CLI to exit.
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";

export async function runBrowserFixture(root, html) {
  const python = process.env.ASTRISM_TEST_PYTHON || "python";
  const driver = fileURLToPath(new URL("./browser-fixture.py", import.meta.url));
  const child = spawn(python, [driver], {
    stdio: ["pipe", "inherit", "inherit"],
    env: { ...process.env, PYTHONUTF8: "1", PYTHONIOENCODING: "utf-8" },
  });
  const completed = new Promise((resolve, reject) => {
    child.once("error", reject);
    child.once("exit", (code, signal) => {
      if (code === 0) resolve();
      else reject(new Error("Browser fixture failed: " + (signal || code)));
    });
  });
  // A missing Python executable can also close stdin before it is written.
  child.stdin.on("error", () => {});
  child.stdin.end(JSON.stringify({ root, html }), "utf8");
  await completed;
}

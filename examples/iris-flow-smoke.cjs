// Offline Edge test of the real app entry. No native file picker, network,
// clipboard write, model, or project files are used by these fixtures.
const { chromium } = require("playwright");
const assert = require("node:assert/strict");
const path = require("node:path");

(async () => {
  const browser = await chromium.launch({...(process.env.ASTRISM_CHROMIUM_PATH?{executablePath:process.env.ASTRISM_CHROMIUM_PATH}:{channel:"msedge"}), headless:true});
  try {
    const page = await browser.newPage({viewport: {width:1380,height:880}});
    await page.addInitScript(() => localStorage.setItem("astrism.onboardingDone", "1"));
    page.setDefaultTimeout(12000);
    const errors = [];
    page.on("pageerror", err => errors.push(err.message));
    const root = path.resolve(__dirname, "../src");
    await page.route("**/*", route => {
      const url = new URL(route.request().url());
      const file = path.resolve(root, "." + url.pathname);
      return url.hostname === "panel.test" && file.startsWith(root + path.sep)
        ? (require("node:fs").existsSync(file)?route.fulfill({path:file}):route.fulfill({status:404,body:"Not found"})) : route.abort();
    });
    const a = "D:\\code\\demo-a", b = "D:\\code\\demo-b";
    await page.addInitScript(dirs => localStorage.setItem("astrism.recent-dirs", JSON.stringify(dirs)), [a,b]);
    await page.goto("http://panel.test/index.html",{waitUntil:"domcontentloaded",timeout:60000});
    const q = selector => page.locator(selector);
    await q("[data-view=settings]").click();
    await q("[data-uipref-val=pro]").click();
    await q("#settings-close-btn").click();
    await q("[data-subview=new_chat]").click();
    await page.evaluate(async cwd=>{
      const {api}=await import("/scripts/api.js");
      const {openProjectFiles}=await import("/scripts/views/project-files.js");
      api.projectFilesPick=async root=>({root,token:"fixture"});
      api.projectFilesList=async()=>({entries:[]});
      api.projectFilesPreview=async(token,file)=>{
        window.opened=file;
        const text="const example = 1;\n".repeat(1250);
        return {kind:"text",text,size:text.length};
      };
      await openProjectFiles(cwd);
    },a);
    await q('[data-tab="arch"]').click();
    const dock=q("#project-files-dock");
    await dock.getByRole("heading",{name:"项目功能地图"}).waitFor();
    await dock.getByRole("button",{name:"调用链",exact:true}).click();
    await dock.locator(".if-point.is-center").waitFor();
    await dock.getByText("全屏展开",{exact:true}).click();
    const modal=q("dialog.iris-arch-dialog");
    await modal.locator(".if-point.is-center").waitFor();
    await modal.getByText("模块关系",{exact:true}).click();
    assert(await modal.locator(".if-module").count()>1);
    await modal.locator(".if-module:not(.is-center)").first().click();
    await modal.getByText("目录依赖",{exact:true}).click();
    await modal.locator(".iris-arch-node").first().waitFor();
    await modal.getByText("调用链",{exact:true}).click();
    const input=modal.locator(".if-search");
    async function locate(name){await input.fill(name);await input.press("Enter")}
    await locate("load");
    await modal.getByText("追到…",{exact:true}).click();
    await locate("scan_project_architecture");
    assert.equal(await modal.locator(".if-point").count(),4);
    assert.equal(await modal.locator(".if-site").count(),3);
    await modal.locator(".if-site .if-source").nth(1).click();
    await q('[data-source-line="1150"].is-intent-target').waitFor();
    assert.equal(await page.evaluate(()=>window.opened),"src/scripts/api.js");
    assert.deepEqual(errors,[]);
    console.log("PASS project flow, overview, dependency mode, directed path and source jump");
  }finally{await browser.close()}
})().catch(err=>{console.error(err);process.exitCode=1});

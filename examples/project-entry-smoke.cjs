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
    const action = async name => {
      await q("#library-more").click();
      await page.getByRole("menuitem",{name,exact:true}).click();
    };
    await q("[data-subview=new_chat]").click();
    await q("[data-open-project]").first().click();
    const cwd = await q("[data-open-project]").first().getAttribute("data-project-path");
    const mode = async value => {
      await q("[data-view=settings]").click();
      await q(`[data-uipref-val=${value}]`).click();
      await q("#settings-close-btn").click();
    };
    assert(await q("[data-view=trace]").isHidden());
    assert(await q("[data-hub-tab=worktree]").isHidden());
    await q("#library-more").click();
    await page.getByRole("menuitem",{name:"浏览项目文件"}).waitFor();
    assert.equal(await page.getByRole("menuitem",{name:/Git|功能地图/}).count(),0);
    await page.keyboard.press("Escape");
    const toggle = q("#interface-mode-toggle");
    assert.equal(await q(".brand-name").innerText(),"Astrism");
    assert.equal(await toggle.innerText(),"Core");
    const theme = () => q("html").getAttribute("data-theme");
    const coreTheme = await theme();
    await toggle.click();
    assert.equal(await theme(),"dark");
    assert.equal(await toggle.innerText(),"Pro");
    await q("[data-view=settings]").click();
    assert.equal(await q("[data-uipref-val=pro]").getAttribute("aria-pressed"),"true");
    await q("#settings-close-btn").click();
    await q("[data-hub-tab=worktree]").waitFor();
    assert(await q("#library-logic").isHidden());
    await action("功能地图");
    await q("dialog.iris-arch-dialog").getByRole("heading",{name:"项目功能地图"}).waitFor();
    await q("dialog.iris-arch-dialog").getByRole("button",{name:"调用链",exact:true}).click();
    await q("dialog.iris-arch-dialog .if-point.is-center").waitFor();
    await q("dialog.iris-arch-dialog").getByText("关闭",{exact:true}).click();
    await page.evaluate(async () => {
      const {api}=await import("/scripts/api.js");
      api.reviewGit=async (cwd,action,args)=>{
        if(action==="diff")return {id:"sample",text:"@@ -1 +1 @@\n-old\n+new\n"};
        if(["stage","unstage","stage_all"].includes(action)){
          if(action==="stage_all"&&args.paths.join()!=="README.md")throw Error("wrong paths");
          window.staged=action!=="unstage";
          return {staged_id:"next",working:window.staged?[]:["README.md"],staged:window.staged?["README.md"]:[]};
        }
        window.stateReads=(window.stateReads||0)+1;
        if(action!=="state")throw Error("unexpected Git action");
        window.gitRoot=cwd;
        return {version:{head:"abc",branch:"feature",base:"main",remote:"a/b"},
          linked:false,working:window.staged?[]:["README.md"],staged:window.staged?["README.md"]:[],committed:[]};
      };
    });
    assert(await q("#library-git").isHidden());
    await action("Git");
    await q(".git-review [data-actions]").getByText("Commit",{exact:true}).waitFor();
    assert.equal(await page.evaluate(()=>window.gitRoot),cwd);
    assert(await q(".git-review").getByText("Push",{exact:true}).isEnabled());
    const commit=q(".git-review").getByText("Commit",{exact:true});
    await q(".git-review input").fill("Keep this draft");
    assert(await commit.isDisabled());
    await q('[aria-label="暂存文件 README.md"]').click();
    await q('[aria-label="取消暂存 README.md"]').waitFor();
    assert(await commit.isEnabled());
    assert.equal(await q(".git-review input").inputValue(),"Keep this draft");
    await q('[aria-label="取消暂存 README.md"]').click();
    await q('[aria-label="暂存文件 README.md"]').waitFor();
    assert(await commit.isDisabled());
    await q(".git-review").getByText("全部暂存",{exact:true}).click();
    await q(".hub-confirm-ok").click();
    await q('[aria-label="取消暂存 README.md"]').waitFor();
    assert.equal(await page.evaluate(()=>window.stateReads),1);
    await q(".git-review").getByText("Pull Request",{exact:true}).click();
    await q(".git-review input").fill("Test PR");
    assert(await q(".git-review").getByText("开 PR",{exact:true}).isEnabled());
    await q(".git-review [data-close]").click();
    await q(".rail-btn[data-view=trace]").click();
    await q(".tr-list .tr-empty").waitFor();
    await page.evaluate(async () => (await import("/scripts/api.js")).api.herdrAgentSend("preview","trace-smoke"));
    await q(".tr-detail").getByText("trace-smoke",{exact:true}).waitFor();
    await q(".tr-filter-btn[data-filter=stella]").click();
    await q(".tr-list [data-filter=all]").click();
    assert.equal(await q(".tr-item").count(),1);
    page.once("dialog",dialog=>dialog.accept());
    await q(".tr-head [data-action=clear]").click();
    await q(".tr-list .tr-empty").waitFor();
    await toggle.click();
    assert.equal(await toggle.innerText(),"Core");
    assert.equal(await theme(), coreTheme);
    await q("#view-herdr").waitFor();
    assert(await q("[data-view=bridge]").isHidden());
    await mode("pro");
    assert.equal(await toggle.innerText(),"Pro");
    assert.equal(await theme(),"dark");
    await q("[data-view=settings]").click();
    await q("[data-theme-opt=light]").click();
    await q("#settings-close-btn").click();
    await page.reload();
    await q("[data-view=trace]").waitFor();
    assert.equal(await toggle.innerText(),"Pro");
    assert.equal(await theme(),"light");
    await toggle.press("Space");
    assert.equal(await theme(),coreTheme);
    await q("#library-more").waitFor();
    assert(await q("[data-view=trace]").isHidden());
    assert.deepEqual(errors,[]);
    console.log("PASS project logic, Git entry, live trace, filter and clear");
  } finally { await browser.close(); }
})().catch(err=>{console.error(err);process.exitCode=1});

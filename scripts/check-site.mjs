import { investigateRetry } from "./site-retry-window.mjs";
import { investigateTopUp } from "./site-top-up.mjs";
import { investigateBundle, rejectSwappedBundleWitness } from "./site-bundle-exercise.mjs";
import { checkMarkdown } from "./site-markdown.mjs";
// Acceptance for the assembled static site and its real production WASM engine.
// This owns an ephemeral localhost server: no existing server, mocks or uploads.
import { investigateBackup } from "./site-backup-exercise.mjs";
import { investigateDelivery } from "./site-delivery-exercise.mjs";
import { investigateFence, investigateInvitations } from "./site-identity-exercise.mts";
import { compareRustWorkers, inspectInbox } from "./site-inbox-exercise.mts";
import { investigateGarden } from "./site-garden-exercise.mts";
import { investigatePrintShop } from "./site-print-shop.mjs";
import { authorStartup } from "./site-startup-exercise.mjs";
import { compareWorkers } from "./site-retry-exercise.mjs";
import { runRollbackDeclarations, discoverWorkspaceChecks, exploreRollbackWorkspace, openWorkspaceModel, rejectStaleWorkspaceTrace, rejectUnexpectedRollbackFields } from "./site-rollback-workspace.mts";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import fs from "node:fs/promises";
import { serveSite } from "./site-server.mjs";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
const root = fileURLToPath(new URL("..", import.meta.url));
const require = createRequire(new URL("../crates/web/bridge/package.json", import.meta.url));
const { chromium, webkit, expect } = require("@playwright/test");
const dist = path.join(root, "target/site");
const artifacts = path.join(root, "target/site-browser-artifacts");
const resultsPath = path.join(root, "target/site-browser-results.json");
await fs.mkdir(artifacts,{recursive:true});
const {server, origin} = await serveSite(dist);
const results=[];
const started=new Date().toISOString();
async function noOverflow(page){
  assert(await page.evaluate(()=>document.documentElement.scrollWidth<=window.innerWidth+1),`page overflow at ${page.url()}`);
}
async function imagesLoaded(page,count){
  const images=page.locator("article img[src$='.svg']");
  await expect(images).toHaveCount(count);
  for(const image of await images.all()){
    await expect(image).toBeVisible();
    await expect.poll(()=>image.evaluate((element)=>element.complete&&element.naturalWidth>0)).toBe(true);
    assert(await image.getAttribute("alt"),"diagram requires descriptive alternative text");
  }
}
async function rollbackLesson(page) {
  const run = page.locator("#lesson-run");
  const output = page.locator("#lesson-result");
  const result = async (label, expected) => {
    await expect(run).toHaveText(label);
    await run.click();
    await expect(output).toContainText(expected);
    await noOverflow(page);
    return JSON.parse(await page.locator("#lesson-evidence").textContent()).report;
  };
  const copy = page.getByRole("button",{name:"Copy to Markdown",exact:true});
  const preview = page.locator(".page-copy details");
  const manual = page.getByRole("textbox",{name:"Markdown for manual copying"});
  await page.evaluate(() => {
    Object.defineProperty(navigator,"clipboard",{configurable:true,value:{
      writeText:async text => { window.copied = text; }
    }});
  });
  const markdown = await fs.readFile(path.join(dist,"docs/models/rollback/index.md"),"utf8");
  await expect(copy).toBeEnabled();
  await copy.press("Enter");
  await expect(page.locator(".page-copy [role=status]")).toHaveText("Markdown copied.");
  assert.equal(await page.evaluate(() => window.copied),markdown);
  const model = "examples/rollback/rollback.model";
  const original = await fs.readFile(path.join(root, model), "utf8");
  assert.equal(await fs.readFile(path.join(dist, model), "utf8"), original);
  await expect(page.locator("#lesson-source")).toHaveValue(original);
  const small = page.locator("#lesson-small");
  await small.check();
  await run.click();
  await expect(output).toContainText("unresolved");
  const cutoff = JSON.parse(await page.locator("#lesson-evidence").textContent());
  assert.equal(cutoff.ok ? cutoff.report.outcome : cutoff.error.kind, "cutoff");
  await expect(run).toHaveText("Run the check");
  await expect(page.locator("#lesson-download")).toBeHidden();
  await expect(preview).toContainText("unresolved");
  await small.uncheck();
  await expect(preview).toBeHidden();
  await expect(page.locator("#lesson-evidence")).toBeEmpty();
  const first = await result("Run the check", "4. deliver(Upgrade)");
  await expect(output).toContainText("Operator requested V1. Device runs V2.");
  await expect(page.locator("#lesson-download")).toBeVisible();
  assert.equal(first.outcome, "violation");
  assert.equal(JSON.parse(first.trace).payload.source_sha256, createHash("sha256").update(original).digest("hex"));
  assert.equal(first.stats.states, "8");
  const replay = await result("Replay the trace", "Replay verified");
  assert.deepEqual(replay.witness, first.witness);
  const comparison = await result("Try FIFO", "blocked at call 3");
  await expect(output).toContainText("3. deliver(RollbackCommand)");
  assert.equal(comparison.baseline.origin, "supplied");
  assert.equal(comparison.baseline.replay.trace, first.trace);
  const working = await result("Check FIFO", "holds · 6 states");
  assert.deepEqual(working.branches.sites[0].entered, [true,true]);
  await expect(output).toContainText("Quiescent was both false and true");
  await result("Find an empty queue", "found");
  const blocked = await result("Disable delivery and check", "holds · 3 states");
  assert.deepEqual(blocked.branches.sites[0].entered, [true,false]);
  await expect(output).toContainText("The convergence guarantee was never exercised");
  await expect(page.locator("#lesson-download")).toBeHidden();
  await result("Check completion again", "unreachable");
  await result("Restore delivery and check", "found");
  await expect(run).toBeHidden();
  await preview.locator("summary").click();
  await preview.getByRole("button",{name:"Copy with guided results",exact:true}).click();
  await expect(preview.locator("[aria-live]")).toHaveText("Copied with guided results.");
  const observed = await page.evaluate(() => window.copied);
  assert(observed.startsWith(markdown));
  const extra = observed.slice(markdown.length);
  await preview.getByRole("button",{name:"Copy results only",exact:true}).click();
  await expect(preview.locator("[aria-live]")).toHaveText("Results copied.");
  assert.equal(await page.evaluate(() => window.copied),extra);
  assert.equal(extra.match(/^### /gm).length,8);
  assert(extra.includes("blocked at call 3") && extra.includes("Quiescent was never true"));
  await page.locator("#lesson-source").fill("model Broken {");
  await expect(preview).toBeHidden();
  await page.evaluate(() => { navigator.clipboard.writeText = async () => {throw Error("Denied");}; });
  await copy.click();
  await expect(manual).toHaveValue(markdown);
  await expect(manual).toBeFocused();
  await expect(output).toContainText("Source changed");
  await expect(page.locator("#lesson-evidence")).toBeEmpty();
  await page.locator("#lesson-reset").click();
  await expect(run).toHaveText("Run the check");
  return comparison.work;
}

async function revealAnswer(page, phrase) {
  const answer = page.locator("article details").filter({hasText: phrase});
  const paragraph = answer.locator("p").filter({hasText: phrase});
  await expect(paragraph).toHaveCount(1);
  await expect(paragraph).toBeHidden();
  await answer.locator("summary").click();
  await expect(paragraph).toBeVisible();
  await answer.locator("summary").click();
}

async function replayEditedLesson(page, origin, mount) {
  await page.goto(origin + mount + "docs/getting-started/");
  await revealAnswer(page, "The FIFO check holds");
  await page.locator("article").getByRole("link", {name: "Can an upgrade undo a rollback?", exact: true}).click();
  await expect(page).toHaveURL(origin + mount + "docs/models/rollback/");
  await page.locator("#lesson-code summary").click();
  const source = page.locator("#lesson-source");
  const original = await source.inputValue();
  const edited = "// Δ — rack 2\n" + original;
  await source.fill(edited);
  await page.locator("#lesson-run").click();
  await expect(page.locator("#lesson-result")).toContainText("violation");
  async function download(id, name, mimeType) {
    const ready = page.waitForEvent("download");
    await page.locator(id).click();
    const file = await ready;
    assert.equal(file.suggestedFilename(), name);
    return {name, mimeType, buffer: await fs.readFile(await file.path())};
  }
  const model = await download("#lesson-model", "rollback.model", "text/plain");
  const trace = await download("#lesson-download", "rollback.trace.json", "application/json");
  assert.equal(model.buffer.toString(), edited);
  const response = JSON.parse(await page.locator("#lesson-evidence").textContent());
  assert.equal(trace.buffer.toString(), response.report.trace);
  await page.locator("#rollback-lesson a").click();
  await page.getByRole("link", {name: "browser workbench", exact: true}).click();
  await expect(page).toHaveURL(origin + mount + "workbench/");
  await expect(page.locator("#run")).toBeEnabled();
  for (const buffer of [Buffer.from(original), model.buffer]) {
    await page.locator("#source-file").setInputFiles({...model, buffer});
    await expect(page.locator(".cm-content")).toContainText(buffer.toString().split("\n")[0]);
    await expect(page.locator("#run")).toBeEnabled();
    await page.locator("#trace-file").setInputFiles(trace);
    await expect(page.locator("#trace-status")).toContainText("local trace is loaded");
    await page.locator("#replay").click();
    if (buffer === model.buffer) {
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
      const state = page.locator("#step-index");
      await state.fill("4");
      await state.blur();
      await expect(page.locator("#selected-step")).toContainText("4. deliver");
      await expect(page.locator("#selected-step")).toContainText("Upgrade");
    } else {
      await expect(page.locator("#engine-error")).toContainText("trace source digest does not match this model");
    }
  }
}

async function partialContrast(page, work) {
  // Let the engine finish the path assessment but run short in the FIFO search.
  await page.evaluate(limit => {
    const send = Worker.prototype.postMessage;
    Worker.prototype.postMessage = function(data) {
      const envelope = JSON.parse(data);
      const request = JSON.parse(envelope.request);
      if (request.operation === "contrast") {
        Worker.prototype.postMessage = send;
        envelope.request = JSON.stringify({...request, work_limit: limit});
      }
      return send.call(this, JSON.stringify(envelope));
    };
  }, String(BigInt(work) - 1n));
  const run = page.locator("#lesson-run");
  for (const label of ["Run the check", "Replay the trace", "Try FIFO"]) {
    await expect(run).toHaveText(label);
    await run.click();
  }
  await expect(page.locator("#lesson-result")).toContainText("comparison remains unresolved");
  const {report} = JSON.parse(await page.locator("#lesson-evidence").textContent());
  assert.equal(report.status, "cutoff");
  assert.equal(report.alternative.search_status, "cutoff");
  const summary = page.locator(".page-copy details pre");
  await expect(summary).toContainText("comparison remains unresolved");
  await expect(summary).not.toContainText("holds ·");
  await expect(summary).toContainText("Replay verified");
  assert.equal(report.assessment.path.blocked_step.call, 3);
  await expect(run).toHaveText("Try FIFO");
  await run.click();
  await expect(run).toHaveText("Check FIFO");
  await expect(summary).not.toContainText("comparison remains unresolved");
}

async function delayedLessonResult(context, url) {
  const page = await context.newPage();
  try {
    await page.addInitScript(() => {
      const NativeWorker = window.Worker;
      window.Worker = class extends NativeWorker {
        constructor(...args) {
          super(...args);
          this.addEventListener("message", event => {
            if (JSON.parse(event.data).type !== "result" || window.releaseResult) return;
            event.stopImmediatePropagation();
            window.releaseResult = () => this.onmessage(event);
          });
        }
      };
    });
    await page.goto(url);
    const run = page.locator("#lesson-run");
    await run.click();
    await page.waitForFunction(() => typeof window.releaseResult === "function", null, {timeout: 15000});
    await page.locator("#lesson-small").check();
    await run.click();
    await expect(page.locator("#lesson-result")).toContainText("unresolved");
    await page.evaluate(() => window.releaseResult());
    await expect(page.locator("#lesson-result")).toContainText("unresolved");
    await expect(run).toHaveText("Run the check");
    await expect(page.locator("#lesson-download")).toBeHidden();
    await page.locator("#lesson-reset").click();
    await expect(page.locator("#lesson-small")).not.toBeChecked();
    await run.click();
    await expect(run).toHaveText("Replay the trace");
    await page.locator("#lesson-code summary").click();
    await page.locator("#lesson-source").fill("model Changed {");
    await expect(run).toHaveText("Run the check");
    await expect(page.locator("#lesson-download")).toBeHidden();
    await expect(page.locator("#lesson-evidence")).toBeEmpty();
  } finally {
    await page.close();
  }
}

async function malformedLessonResults(context, url) {
  const page = await context.newPage();
  try {
    await page.addInitScript(() => {
      const NativeWorker = window.Worker;
      window.Worker = class extends NativeWorker {
        postMessage(data) {
          const envelope = JSON.parse(data);
          const request = JSON.parse(envelope.request);
          let report;
          if (request.operation === "check" && !sessionStorage.getItem("sentBrokenCheck")) {
            sessionStorage.setItem("sentBrokenCheck", "yes");
            report = {
              kind: "check", outcome: "violation", trace: "{}",
              selection: {scenario: request.scenario, property: request.property},
              stats: {states: "8"},
            };
          } else if (request.operation === "replay") {
            report = {kind: "replay"};
          } else {
            return super.postMessage(data);
          }
          const response = JSON.stringify({ok: true, report});
          const event = {type: "result", id: envelope.id, revision: envelope.revision, response};
          this.dispatchEvent(new MessageEvent("message", {data: JSON.stringify(event)}));
        }
      };
    });
    await page.goto(url);
    const run = page.locator("#lesson-run");
    await run.click();
    await expect(page.locator("#lesson-result")).toContainText("Could not interpret");
    await expect(page.locator("#lesson-download")).toBeHidden();
    await expect(run).toHaveText("Run the check");
    await run.click();
    await expect(run).toHaveText("Replay the trace");
    await run.click();
    await expect(page.locator("#lesson-result")).toContainText("Could not interpret");
    await expect(run).toHaveText("Replay the trace");
  } finally {
    await page.close();
  }
}

async function damagedExercise(context, url) {
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  try {
    for (const payload of ["{}", "{", "stale"]) {
      await page.route(url, async route => {
        const response = await route.fetch();
        const html = await response.text();
        const body = html.replace(/(<div hidden id="rollback-exercise">)(.*?)(<\/div>)/s,
          (_, start, data, end) => start + (payload === "stale"
            ? data.replace(/[a-f0-9]{64}/, "0".repeat(64)) : payload) + end);
        assert.notEqual(body, html);
        await route.fulfill({response, body});
      }, {times: 1});
      await page.goto(url);
      if (payload === "stale") {
        await page.locator("#lesson-run").click();
        await expect(page.locator("#lesson-result")).toContainText("Could not interpret");
        await expect(page.locator("#lesson-download")).toBeHidden();
      } else {
        await expect(page.locator("#rollback-lesson")).toBeHidden();
      }
      await expect(page.locator("#lesson-fallback a")).toBeVisible();
    }
    assert.deepEqual(errors, []);
  } finally {
    await page.close();
  }
}

async function lessonRecovery(browser, url) {
  const stale = await browser.newPage();
  try {
    await stale.route("**/index.md", route => route.fulfill({contentType:"text/markdown", body:"# Stale"}));
    await stale.goto(url);
    const status = stale.locator(".page-copy [role=status]");
    await expect(status).toContainText("Could not verify");
    await stale.locator("#lesson-reset").click();
    await expect(status).toContainText("Could not verify");
    await expect(stale.getByRole("button",{name:"Copy to Markdown",exact:true})).toBeDisabled();
  } finally {
    await stale.close();
  }
  const offline = await browser.newContext({javaScriptEnabled: false});
  try {
    const page = await offline.newPage();
    await page.goto(url);
    await expect(page.locator("#rollback-lesson")).toBeHidden();
    await page.locator("#lesson-fallback a").click();
    await expect(page.locator("#run-the-checks-locally")).toContainText("--baseline-trace");
    await expect(page).toHaveURL(url + "#run-the-checks-locally");
  } finally {
    await offline.close();
  }

  const page = await browser.newPage();
  try {
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    await page.route("**/rollback.js", route => route.abort(), {times: 1});
    await page.goto(url);
    await expect(page.getByRole("alert")).toContainText("interactive lesson could not load");
    await expect(page.locator("#lesson-fallback a")).toBeVisible();
    await expect(page.locator("#lesson-run")).toBeHidden();
    assert.deepEqual(errors, []);
    await page.reload();
    const run = page.locator("#lesson-run");
    await expect(run).toBeVisible();
    const output = page.locator("#lesson-result");
    await page.route("**/engine-worker.js", route => route.abort(), {times: 1});
    await run.press("Enter");
    await expect(output).toContainText("could not load");
    await expect(page.locator("#lesson-fallback a")).toBeVisible();
    await expect(page.locator("#lesson-download")).toBeHidden();

    // Hold the actual worker load until the learner cancels the pending check.
    let release;
    const gate = new Promise(resolve => { release = resolve; });
    await page.route("**/engine-worker.js", async route => {
      await gate;
      await route.continue().catch(() => {});
    }, {times: 1});
    try {
      const loading = page.waitForRequest("**/engine-worker.js");
      await run.press("Enter");
      await loading;
      await page.locator("#lesson-cancel").press("Enter");
      await expect(output).toContainText("Cancelled");
      await expect(page.locator("#lesson-evidence")).toBeEmpty();
    } finally {
      release();
    }
    await run.press("Enter");
    await expect(output).toContainText("4. deliver(Upgrade)");
    await expect(page.locator("#lesson-fallback")).toBeHidden();
  } finally {
    await page.close();
  }
}

async function journey(browser,browserName,mount,viewport){
  const name=`${browserName}-${viewport.width<500?"mobile":"desktop"}-${mount==="/"?"root":"nested"}`;
  const directory=path.join(artifacts,name);
  await fs.mkdir(directory,{recursive:true});
  const context=await browser.newContext({viewport,deviceScaleFactor:1});
  const page=await context.newPage();
  page.setDefaultTimeout(15_000);
  const errors=[];
  const failures=[];
  const networkViolations=[];
  page.on("pageerror",error=>errors.push([page.url(), String(error), error.stack]));
  page.on("response",response=>{if(response.status()>=400)failures.push(`${response.status()} ${response.url()}`);});
  page.on("request",request=>{
    if(request.method()!=="GET")networkViolations.push(`${request.method()} ${request.url()}`);
    if(new URL(request.url()).origin!==origin)networkViolations.push(`external ${request.url()}`);
  });
  const shot=async(label)=>{await noOverflow(page);await page.screenshot({path:path.join(directory,`${label}.png`)});};
  try{
    await page.goto(origin+mount);
    await expect(page.getByRole("heading",{level:1})).toContainText("Which version will run?");
    await page.getByRole("link",{name:"Run the Rollback walkthrough",exact:true}).click();
    await expect(page).toHaveURL(origin+mount+"docs/models/rollback/");
    await revealAnswer(page, "Both messages can arrive");
    const work = await rollbackLesson(page);
    await exploreRollbackWorkspace(page, expect);
    if (mount === "/" && viewport.width > 500) {
      await rejectStaleWorkspaceTrace(context, page.url(), expect);
      await openWorkspaceModel(context, page.url(), expect);
      await discoverWorkspaceChecks(context, page.url(), expect);
      await partialContrast(page, work);
      await delayedLessonResult(context, page.url());
      await malformedLessonResults(context, page.url());
      await rejectUnexpectedRollbackFields(context, page.url(), expect);
      await damagedExercise(context, page.url());
      await lessonRecovery(browser, page.url());
    }
    await noOverflow(page);
    await compareWorkers(page, expect);
    await investigateDelivery(page, expect, origin, mount);
    await page.goto(origin+mount+"docs/models/rollback/");
    await runRollbackDeclarations(page, expect);
    await replayEditedLesson(page, origin, mount);
    await page.goto(origin+mount);
    await page.getByRole("link",{name:"Open Rollback in Workbench",exact:true}).click();
    await expect(page).toHaveURL(origin+mount+"workbench/?example=rollback");
    await expect(page.locator("#scenario")).toHaveValue("reorderable");
    await expect(page.locator("#property")).toHaveValue("ConvergedWhenQuiescent");
    await expect(page.locator("#run")).toBeEnabled();
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
    await page.goto(origin+mount);
    // WebKit follows platform link-tab preferences. Focus the actual anchor and
    // test keyboard activation independently of that operating-system setting.
    const documentation=page.getByRole("link",{name:"Documentation",exact:true});
    await documentation.focus();
    await expect(documentation).toBeFocused();
    await shot("landing");
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(origin+mount+"docs/");
    const article=page.locator("article");
    // Keep the landing page at page granularity. Section links belong on each page.
    await expect(article.locator(".toctree-wrapper .toctree-l2")).toHaveCount(0);
    await expect(article.getByRole("link",{name:"Investigate a delayed write",exact:true})).toHaveAttribute("href","fencing/");
    await expect(article.locator(".toctree-wrapper .caption-text")).toHaveText([
      "Tutorials","How-to guides","Reference","Explanations","Contributor guide",
    ]);
    await expect(article.getByRole("link",{name:"Task guides",exact:true})).toHaveAttribute("href","how-to/");
    await expect(article.getByRole("link",{name:"Language and interfaces",exact:true})).toHaveAttribute("href","reference/");
    await article.getByRole("link",{name:"Rollback walkthrough",exact:true}).click();
    await expect(page).toHaveURL(origin+mount+"docs/models/rollback/");
    await article.getByRole("link",{name:"CLI contrast guide",exact:true}).click();
    await expect(page).toHaveURL(origin+mount+"docs/how-to/#rollback-policy-contrast");
    await expect(article.getByRole("heading",{name:"Follow a failing schedule under another policy"})).toBeInViewport();
    await investigateBundle(page, expect);
    await rejectSwappedBundleWitness(page, expect);
    await page.goto(origin+mount+"docs/");
    await article.getByRole("link",{name:"What a model can tell you",exact:true}).click();
    await expect(page).toHaveURL(origin+mount+"docs/foundations/");
    await expect(page.getByRole("heading",{name:"Completion, cutoff and replay",exact:false})).toBeVisible();
    await page.getByRole("heading",{level:1}).scrollIntoViewIfNeeded();
    await shot("foundations");
    await page.goto(origin+mount+"docs/tutorial/");
    await expect(article).toContainText("Some commands deliberately exit");
    await expect(article).toContainText("The negative control omits the dependency guard");
    await imagesLoaded(page,2);
    await expect(article).toContainText("illustration");
    await page.getByRole("heading",{level:1}).scrollIntoViewIfNeeded();
    await shot("tutorial");
    await authorStartup(page, expect);
    await investigateBackup(page, expect, origin, mount);
    await investigateTopUp(page, expect, origin, mount);
    await investigateGarden(page, expect, origin, mount);
    await investigatePrintShop(page, expect, origin, mount);
    await compareRustWorkers(page, expect, origin, mount);
    await inspectInbox(page, expect, origin, mount);
    await investigateRetry(page, expect, origin, mount);
    await investigateInvitations(page, expect, origin, mount);
    await imagesLoaded(page,1);
    await expect(article).toContainText("illustrative");
    await expect(article).toContainText("Teaching comments");
    await expect(article).toContainText("This is the safety boundary");
    await page.getByRole("heading",{level:1}).scrollIntoViewIfNeeded();
    await shot("fencing-tutorial");
    await investigateFence(page, expect);
    await page.goto(origin+mount+"docs/session-reads/");
    await article.getByRole("link",{name:"Open Session reads after failover",exact:true}).click();
    await expect(page).toHaveURL(origin+mount+"workbench/?example=session-reads");
    await expect(page.locator("#scenario")).toHaveValue("Immediate");
    await expect(page.locator("#property")).toHaveValue("ReadsOwnWrite");
    await expect(page.locator(".guide-purpose")).toContainText("Which call stops working");
    // Exercise linked navigation through the catalog, including at the submount.
    await page.goto(origin+mount);
    await page.getByRole("link",{name:"Documentation",exact:true}).click();
    await article.getByRole("link",{name:"Worked examples",exact:true}).click();
    await article.getByRole("link",{name:"Lease fencing",exact:true}).click();
    await expect(page).toHaveURL(origin+mount+"docs/models/fencing/");
    await expect(article).toContainText("What the state represents");
    await expect(article).toContainText("What this does not establish");
    await expect(article).toContainText("Persistent observer of the greatest explicitly acknowledged fence");
    await expect(article).toContainText("Download the canonical source to run it.");
    await shot("fencing-model");
    await article.getByRole("link",{name:"Open in the workbench",exact:true}).click();
    await expect(page).toHaveURL(origin+mount+"workbench/?example=fencing");
    await expect(page.locator("#example")).toHaveValue("fencing");
    await expect(page.locator("#run")).toBeEnabled();
    await expect(page.locator(".guide-purpose")).toContainText("after the resource acknowledges");
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","holds");
    await expect(page.locator("#stat-states")).toHaveText("128");
    await expect(page.locator(".stats dd").nth(2)).toHaveText("512");
    await page.locator(".model-guide").scrollIntoViewIfNeeded();
    await shot("workbench-guide");
    await page.locator("#scenario").selectOption("LeaseOnly");
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
    await expect(page.locator("#evidence-interpretation")).toContainText("Use a separate check to explore other executions.");
    await page.locator("#example").selectOption("print-shop");
    await expect(page.locator("#scenario")).toHaveValue("RoutineInspection");
    await expect(page.locator("#property")).toHaveValue("Recovered");
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","found");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
    await page.locator("#scenario").selectOption("ReadThrough");
    await page.locator("#property").selectOption("NoSkippedPage");
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","holds");
    await page.locator("#property").selectOption("AllOrdersPrinted");
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    assert.deepEqual(networkViolations,[],"no uploads or external service requests");
    assert.deepEqual(errors,[],"no uncaught errors");
    assert.deepEqual(failures,[],"all production assets resolve");
    results.push({name,status:"passed",mount,viewport,states:128,named_edges:512,broken_control:"violation",replay:"valid_replay",screenshots:directory});
    console.log(`PASS ${name}: navigation, teaching, diagrams, real WASM128/512, failure+replay`);
  }catch(error){
    await page.screenshot({path:path.join(directory,"failure.png")}).catch(()=>{});
    results.push({name,status:"failed",error:String(error),errors,failures,networkViolations});
    console.error(`FAIL ${name}: ${error}`);
  }finally{await context.close();}
}
try{
  await checkMarkdown(dist, origin);
  for(const [name,engine] of [["chromium",chromium],["webkit",webkit]]){
    const browser=await engine.launch();
    try{for(const viewport of [{width:1440,height:1000},{width:390,height:844}])for(const mount of ["/","/nested/site/"])await journey(browser,name,mount,viewport);}
    finally{await browser.close();}
  }
}finally{
  await new Promise(resolve=>server.close(resolve));
  const failed=results.filter(result=>result.status!=="passed").length;
  await fs.writeFile(resultsPath,JSON.stringify({started,finished:new Date().toISOString(),passed:results.length-failed,failed,results},null,2)+"\n");
  if(failed||results.length!==8)process.exitCode=1;
}

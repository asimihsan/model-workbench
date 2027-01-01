// Real production WASM, not mocked result payloads. Browser plugin not available;
// regular Playwright is the explicit repeatable Chromium/WebKit acceptance path.
import { createHash } from "node:crypto";
import { createRequire } from "node:module";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { registerContinuationCases } from "./browser-continuation-cases.mts";
import { registerContrastCases } from "./browser-contrast-cases.mjs";
import { registerResultCases } from "./browser-result-cases.mjs";
import { registerGroupCases } from "./browser-group-cases.mjs";
import { registerWorkerBatchCases } from "./browser-worker-batch-cases.mjs";
import {browserBenchmarkIdentity} from "./browser_benchmark_identity.mjs";
const require = createRequire(new URL("../crates/web/bridge/package.json", import.meta.url));
const { test, expect } = require("@playwright/test");
const root = fileURLToPath(new URL("..", import.meta.url));
const sourceByteLimit = Number(fs.readFileSync(path.join(root, "source-limit.bytes"), "utf8"));
const catalog = JSON.parse(fs.readFileSync(path.join(root, "examples/catalog.json"), "utf8")).examples;
const source = (id) => fs.readFileSync(path.join(root, catalog.find((entry) => entry.id === id).source), "utf8");
async function ready(page, route = "/") {
  await page.goto(route);
  await expect(page).toHaveTitle(/Model Workbench/);
  await expect(page.getByRole("heading", {name:"Explore a finite model"})).toBeVisible();
  await expect(page.locator("#run")).toBeEnabled();
}
async function example(page, id) {
  await page.locator("#example").selectOption(id);
  const entry = catalog.find((item) => item.id === id);
  await expect(page.locator("#scenario")).toHaveValue(entry.scenario);
  await expect(page.locator("#property")).toHaveValue(entry.property);
  await expect(page.locator("#run")).toBeEnabled();
}
async function run(page, outcome) {
  await page.locator("#run").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", outcome);
}
async function openSource(page, text) {
  await page.locator("#source-file").setInputFiles({ name:"test.model", mimeType:"text/plain", buffer:Buffer.from(text) });
  await expect(page.locator("#run")).toBeEnabled();
}
async function advance(page) { await page.locator(".advanced summary").click(); }
function heavy() { return source("fair-lock").replaceAll("scope Client = {alice, bob}", "scope Client = exactly 16"); }
async function startHeavy(page) {
  await openSource(page, heavy());
  await page.locator("#scenario").selectOption("Weak");
  await page.locator("#property").selectOption("MutualExclusion");
  await advance(page);
  await page.locator("#execution").selectOption("enumerate");
  await page.locator("#work-limit").fill("18446744073709551615");
  await page.locator("#run").click();
  await expect(page.locator("#cancel")).toBeEnabled();
}

registerContrastCases({test, expect, ready, example, openSource, source});
registerContinuationCases({test, expect, ready, example, openSource, source, run});
registerResultCases({test, expect, ready, example, run});
registerGroupCases({test, expect, ready, example, advance, source, openSource, run});
registerWorkerBatchCases({test, expect, ready});

test("all catalog defaults execute the real browser engine", async ({page}) => {
  const errors=[];
  const requests=[];
  page.on("pageerror",(error)=>errors.push(error.message));
  page.on("request",(request)=>requests.push({url:request.url(),method:request.method()}));
  await ready(page);
  expect(catalog.length).toBeGreaterThanOrEqual(25);
  expect(new Set(catalog.map((entry) => entry.id)).size).toBe(catalog.length);
  for (const entry of catalog) {
    expect(["holds", "violation", "instance_found", "found"], entry.id).toContain(entry.expected_outcome);
    await example(page, entry.id);
    await run(page, entry.expected_outcome);
  }
  expect(errors).toEqual([]);
  expect(requests.every((request)=>request.method==="GET")).toBeTruthy();
  expect(requests.every((request)=>new URL(request.url).origin===new URL(page.url()).origin)).toBeTruthy();
});

test("Ben-Or distinguishes two-round agreement from finality", async ({page}) => {
  await ready(page, "/?example=ben-or");
  await expect(page.locator("#example")).toHaveValue("ben-or");
  await expect(page.locator("#scenario")).toHaveValue("RelaxedDecision");
  await expect(page.locator("#property")).toHaveValue("Agreement");
  for (const scenario of ["OriginalDecisionSchedule", "OriginalEndorsementSchedule"]) {
    await page.locator("#scenario").selectOption(scenario);
    await page.locator("#property").selectOption("Agreement");
    await run(page, "holds");
    await expect(page.locator("#evidence-interpretation")).toContainText("chosen two-round schedule");
    await page.locator("#property").selectOption("Finality");
    await run(page, "holds");
    await page.locator("#property").selectOption("FirstRoundDecision");
    await run(page, "unreachable");
  }
  for (const scenario of ["RelaxedDecision", "RelaxedEndorsement"]) {
    await page.locator("#scenario").selectOption(scenario);
    for (const property of ["Agreement", "Finality"]) {
      await page.locator("#property").selectOption(property);
      await run(page, "violation");
      const download = page.waitForEvent("download");
      await page.locator("#save-trace").click();
      const trace = JSON.parse(fs.readFileSync(await (await download).path(), "utf8"));
      expect(trace.payload).toMatchObject({scenario, property});
      expect(trace.payload.witness.steps).toHaveLength(property === "Agreement" ? 26 : 27);
      await page.locator("#replay").click();
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
      for (const [index, decision] of [["26", "A: Zero, B: One"], ["27", "A: One, B: One"]]) {
        if (index === "27" && property === "Agreement") break;
        await page.locator("#step-index").fill(index);
        await page.locator("#step-index").press("Tab");
        await expect(page.locator("#selected-step")).toContainText(index + ". ");
        const state = page.locator(".witness details").filter({hasText: "Full state"});
        const values = state.locator("dl");
        if (!(await values.isVisible())) await state.locator("summary").click();
        const decisions = values.getByText("decision", {exact: true}).locator("xpath=following-sibling::dd[1]");
        await expect(decisions).toContainText(decision);
      }
    }
  }
  await page.locator("#scenario").selectOption("RepeatedDecision");
  await page.locator("#property").selectOption("MatchingRepeat");
  await run(page, "found");
  await page.locator("#replay").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
  await page.locator("#property").selectOption("Finality");
  await run(page, "holds");
});

test("print shop distinguishes bookmark safety from progress", async ({page}) => {
  await ready(page);
  await example(page, "print-shop");
  await run(page, "found");
  await page.locator("#scenario").selectOption("ReadThrough");
  await page.locator("#property").selectOption("NoSkippedPage");
  await run(page, "holds");
  await page.locator("#property").selectOption("AllOrdersPrinted");
  await run(page, "violation");
});

test("rollback inheritance preserves convergence and the reordered witness", async ({page}) => {
  await ready(page);
  await example(page, "rollback");
  for (const [scenario, outcome] of [["fifo", "holds"], ["reorderable", "violation"]]) {
    await page.locator("#scenario").selectOption(scenario);
    await page.locator("#property").selectOption("Quiescent");
    await run(page, "found");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    await run(page, outcome);
  }
  await page.locator("#replay").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
});

test("durable inbox preserves split-write failure and crash recovery", async ({page}) => {
  await ready(page);
  await example(page, "durable-inbox");
  await run(page, "holds");
  await page.locator("#scenario").selectOption("Split");
  await page.locator("#property").selectOption("AtMostOnce");
  await run(page, "violation");
  await page.locator("#replay").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
  await page.locator("#scenario").selectOption("Safe");
  for (const property of ["CrashBeforeAck", "RecoveredBoth"]) {
    await page.locator("#property").selectOption(property);
    await run(page, "found");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
  }
});

for (const [id, scenario, property, depth] of [
  ["rollback", "reorderable", "ConvergedWhenQuiescent", 4],
  ["durable-inbox", "Split", "AtMostOnce", 5],
]) {
  test(`example expectation annotations preserve the ${id} browser witness`, async ({page}) => {
    const model = source(id);
    const query = `check ${property} in ${scenario}`;
    expect(model.split(query)).toHaveLength(2);
    const witnesses = [];
    await ready(page);
    for (const suffix of ["", " expect violation", " expect holds"]) {
      const annotated = model.replace(query, query + suffix);
      await openSource(page, annotated);
      await page.locator("#scenario").selectOption(scenario);
      await page.locator("#property").selectOption(property);
      await run(page, "violation");
      const saved = page.waitForEvent("download");
      await page.locator("#save-trace").click();
      const download = await saved;
      const trace = JSON.parse(fs.readFileSync(await download.path(), "utf8"));
      expect(trace.payload.source_sha256).toBe(createHash("sha256").update(annotated).digest("hex"));
      witnesses.push(trace.payload.witness);
      await page.locator("#replay").click();
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
    }
    expect(witnesses[0].steps).toHaveLength(depth);
    expect(witnesses[1]).toEqual(witnesses[0]);
    expect(witnesses[2]).toEqual(witnesses[0]);
  });
}

test("photo submission separates capture time from append position", async ({page}) => {
  await ready(page);
  await example(page, "photo-submission");
  await run(page, "violation");
  await page.locator("#replay").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
  await page.locator("#property").selectOption("AlbumComplete");
  await run(page, "found");
  await page.locator("#property").selectOption("SplitImportComplete");
  await run(page, "unreachable");
  await page.locator("#scenario").selectOption("AppendPositionCursor");
  await page.locator("#property").selectOption("NoSubmittedPhotoBehindCursor");
  await run(page, "holds");
  await page.locator("#property").selectOption("AlbumComplete");
  await run(page, "found");
  await page.locator("#property").selectOption("SplitImportComplete");
  await run(page, "found");
  await page.locator("#replay").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
});

test("room four recovers after the wrong doctor refuses the patient", async ({page}) => {
  await ready(page);
  await example(page, "room-four");
  await page.locator("#scenario").selectOption("NameAtTheDoor");
  await page.locator("#property").selectOption("SeenAfterHillRefuses");
  await run(page, "found");
  await page.locator("#replay").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
  await page.locator("#scenario").selectOption("MoveDuringWalk");
  await page.locator("#property").selectOption("SeenAfterHillRefuses");
  await run(page, "unreachable");
});

test("copied logbook isolates the bookmark guard", async ({page}) => {
  await ready(page);
  await example(page, "copied-logbook");
  await page.locator("#scenario").selectOption("AllFaults");
  await page.locator("#property").selectOption("NoPageSkipped");
  await run(page, "violation");
  await page.locator("#scenario").selectOption("PreviousPageKnown");
  await page.locator("#property").selectOption("NoPageSkipped");
  await run(page, "holds");
});

test("shortest queue distinguishes a joinable queue from service", async ({page}) => {
  await ready(page);
  await example(page, "shortest-queue");
  await page.locator("#scenario").selectOption("NeverRopeAll");
  await page.locator("#property").selectOption("OnlyBrokenTillJoinable");
  await run(page, "found");
  await page.locator("#property").selectOption("ShopperIsServed");
  await run(page, "holds");
});

test("library enrollment separates membership from opening the bulletin", async ({page}) => {
  await ready(page);
  await example(page, "library-enrollment");
  await run(page, "found");
  await page.locator("#replay").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
  await page.locator("#scenario").selectOption("ForeignBookmark");
  await page.locator("#property").selectOption("BookmarkWithinBulletin");
  await run(page, "violation");
  await page.locator("#scenario").selectOption("SnapshotOnOpen");
  await page.locator("#property").selectOption("NoOwedAnnouncementSkipped");
  await run(page, "violation");
  await page.locator("#replay").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
  await page.locator("#property").selectOption("ReadAfterOpening");
  await run(page, "found");
});

test("startup generate/save/pin/safety/liveness/unsafe/replay uses one configuration", async ({page}) => {
  await ready(page);
  const queryBar=page.getByRole("region",{name:"Choose a model query"});
  const scenario=queryBar.getByRole("combobox",{name:"Scenario",exact:true});
  const property=queryBar.getByRole("combobox",{name:"Property",exact:true});
  await expect(queryBar.getByRole("combobox",{name:"Example",exact:true})).toHaveValue("startup");
  await run(page,"instance_found");
  const saved = page.waitForEvent("download");
  await page.locator("#save-configuration").click();
  const download=await saved;
  const artifact=fs.readFileSync(await download.path(),"utf8");
  expect(JSON.parse(artifact).version).toBe(1);
  await page.locator("#use-configuration").click();
  await expect(page.locator("#pin-status")).toContainText("Configuration pinned");
  await expect(page.locator("#stale-result")).toContainText("Earlier inputs");
  await property.selectOption("RunningDependencies");
  await run(page,"holds");
  await expect(page.locator("#stale-result")).toHaveCount(0);
  await property.selectOption("EventuallyStarted");
  await run(page,"holds");
  await property.selectOption("UnsafeRunningDependencies");
  await run(page,"violation");
  await page.locator(".step-navigation button").last().click();
  await expect(page.locator("#selected-step")).toContainText("unsafeStart");
  const traceDownload=page.waitForEvent("download");
  await page.locator("#save-trace").click();
  const traceFile=await traceDownload;
  const trace=fs.readFileSync(await traceFile.path(),"utf8");
  await page.locator("#replay").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
  await page.locator("#trace-file").setInputFiles({name:"trace.json",mimeType:"application/json",buffer:Buffer.from(trace)});
  await page.locator("#replay").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
  await page.locator("#clear-pin").click();
  await expect(page.locator("#pin-status")).toContainText("No configuration pinned");
  await page.locator("#instance-file").setInputFiles({name:"instance.json",mimeType:"application/json",buffer:Buffer.from(artifact)});
  await expect(page.locator("#pin-status")).toContainText("Configuration pinned");
  await scenario.selectOption("Unfair");
  await property.selectOption("EventuallyStarted");
  await run(page,"violation");
  await expect(page.locator("#selected-solver")).toContainText("Pinned configuration");
  await expect(page.getByText("Generation: pinned · Coverage: labeled",{exact:true})).toBeVisible();
  await expect(page.locator("#lasso")).toContainText("loop starts");
  await page.locator("#replay").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");

  await page.setViewportSize({width:390,height:844});
  await page.locator("#source-file").setInputFiles({
    name:"fair-lock.model", mimeType:"text/plain", buffer:Buffer.from(source("fair-lock")),
  });
  await expect(page.locator("#pin-status")).toContainText("earlier source");
  await expect(page.locator("#run")).toBeDisabled();
  await page.locator("#run").scrollIntoViewIfNeeded();
  await expect(page.locator("#pin-conflict-message")).toContainText("different model source");
  await expect(page.locator("#pin-conflict-message")).toBeInViewport();
  await expect(page.locator("#run")).toHaveAttribute("aria-describedby","pin-conflict-message");
  const resolvePin=page.getByRole("button",{name:"Clear previous configuration"});
  await resolvePin.focus();
  await page.keyboard.press("Enter");
  await expect(page.locator("#pin-status")).toContainText("No configuration pinned");
  await expect(page.locator("#pin-conflict-message")).toBeEmpty();
  await expect(page.locator("#run")).not.toHaveAttribute("aria-describedby");
  await expect(property).toBeFocused();
  await expect(page.locator("#run")).toBeEnabled();
  await scenario.selectOption("Strong");
  await property.selectOption("MutualExclusion");
  await run(page,"holds");
});

test("fencing controls and valid scenario/property associations", async ({page}) => {
  await ready(page); await example(page,"fencing"); await run(page,"holds");
  await page.locator("#scenario").selectOption("LeaseOnly"); await run(page,"violation");
  await page.locator("#scenario").selectOption("VolatileFence"); await run(page,"violation");
  await page.locator("#replay").click(); await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
  await example(page,"fair-lock");
  await page.locator("#property").selectOption("BothWaiting");
  await page.locator("#scenario").selectOption("Strong");
  await expect(page.locator("#property option[value=BothWaiting]")).toHaveCount(0);
  await page.locator("#property").selectOption("MutualExclusion"); await run(page,"holds");
});

test("all run inputs mark evidence stale, pins remain explicit, large integers stay exact", async ({page}) => {
  await ready(page); await run(page,"instance_found");
  await page.locator("#use-configuration").click();
  await expect(page.locator("#stale-result")).toBeVisible();
  await run(page,"instance_found");
  await advance(page);
  await page.locator("#work-limit").fill("18446744073709551615");
  await expect(page.locator("#stale-result")).toBeVisible();
  await run(page,"instance_found");
  await expect(page.locator("#work-limit")).toHaveValue("18446744073709551615");
  await page.locator("#generation").selectOption("generic"); await expect(page.locator("#stale-result")).toBeVisible();
  await run(page,"instance_found");
  await page.locator("#execution").selectOption("enumerate"); await expect(page.locator("#stale-result")).toBeVisible();
  await run(page,"instance_found");
  await page.locator(".cm-content").press("ControlOrMeta+End");
  await page.keyboard.insertText("\n// source identity changes");
  await expect(page.locator("#pin-status")).toContainText("earlier source");
  await expect(page.locator("#run")).toBeDisabled();
  await page.locator("#clear-pin").click();
  await expect(page.locator("#run")).toBeEnabled();
});

test("editor and file imports enforce the same UTF-8 source boundary as the engine", async ({ page }) => {
  await ready(page);
  const model = "model Edge { predicate I = true scenario S {} find instance I in S } // ";
  const remaining = sourceByteLimit - Buffer.byteLength(model);
  const exact = model + "λ".repeat(Math.floor(remaining / 2)) + " ".repeat(remaining % 2);
  expect(Buffer.byteLength(exact)).toBe(sourceByteLimit);

  const below = model + "λ".repeat(Math.floor((remaining - 1) / 2)) + " ".repeat((remaining - 1) % 2);
  expect(Buffer.byteLength(below)).toBe(sourceByteLimit - 1);
  await openSource(page, below);
  await expect(page.locator(".source-size")).toHaveText(`${sourceByteLimit - 1} / ${sourceByteLimit} bytes`);
  await run(page, "instance_found");

  await openSource(page, exact);
  await expect(page.locator(".source-size")).toHaveText(`${sourceByteLimit} / ${sourceByteLimit} bytes`);
  await expect(page.locator("#scenario")).toHaveValue("S");
  await expect(page.locator("#property")).toHaveValue("I");
  await run(page, "instance_found");

  const oversized = Buffer.from(exact + " ");
  await page.locator("#source-file").setInputFiles({ name: "over.model", mimeType: "text/plain", buffer: oversized });
  await expect(page.locator("#transport-status")).toContainText(`File exceeds the ${sourceByteLimit}-byte limit.`);
  await expect(page.locator(".source-size")).toHaveText(`${sourceByteLimit} / ${sourceByteLimit} bytes`);

  await openSource(page, exact);
  const editor = page.locator(".cm-content");
  await editor.press("End");
  await page.keyboard.insertText("x");
  await expect(page.locator(".source-size.over-limit")).toHaveText(`${sourceByteLimit + 1} / ${sourceByteLimit} bytes`);
  await expect(page.locator("#transport-status")).toContainText(`Model source exceeds the ${sourceByteLimit}-byte limit.`);
  await expect(page.locator("#run")).toBeDisabled();
});

test("Unicode diagnostics, source/artifact limits and cutoff remain distinct", async ({page}) => {
  await ready(page);
  await openSource(page,"model Unicode {\n // é🦀\n var x: Bool\n init { x == false }\n invariant Safe = missing\n scenario S {}\n check Safe in S\n}");
  await page.locator("#run").click();
  await expect(page.locator("#engine-error")).toContainText("missing");
  await expect(page.locator(".cm-lintRange-error")).toHaveText("missing");
  await page.locator("#source-file").setInputFiles({name:"too-large.model",mimeType:"text/plain",buffer:Buffer.alloc(sourceByteLimit + 1, 32)});
  await expect(page.locator("#transport-status")).toContainText(`${sourceByteLimit}-byte limit`);
  await page.locator("#instance-file").setInputFiles({name:"too-large.json",mimeType:"application/json",buffer:Buffer.alloc(16*1024*1024+1,32)});
  await expect(page.locator("#transport-status")).toContainText("16777216-byte limit");
  await example(page,"fencing"); await advance(page);
  await page.locator("#work-limit").fill("0"); await run(page,"cutoff");
  await expect(page.locator("#transport-status")).not.toContainText("timed out");
});

test("cancel and option changes terminate heavy work without accepting stale results", async ({page}) => {
  await ready(page); await startHeavy(page);
  await page.locator("#cancel").click();
  await expect(page.locator("#transport-status")).toContainText("Cancelled");
  await expect(page.locator("#verdict")).toHaveCount(0);
  await page.locator("#run").click(); await expect(page.locator("#cancel")).toBeEnabled();
  await page.locator("#work-limit").fill("0");
  await expect(page.locator("#cancel")).toBeDisabled();
  await run(page,"cutoff");
  await example(page,"fencing"); await run(page,"holds");
});

test("watchdog terminates a real non-yielding WASM search and recovers", async ({page}) => {
  await ready(page); await startHeavy(page);
  await expect(page.locator("#transport-status")).toContainText("timed out after 30 seconds",{timeout:40_000});
  await expect(page.locator("#verdict")).toHaveCount(0);
  await example(page,"fencing"); await run(page,"holds");
});

test("a worker error without a message releases the worker and allows retry", async ({page}) => {
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.addInitScript(() => {
    const send = Worker.prototype.postMessage;
    Worker.prototype.postMessage = function (...args) {
      window.currentWorker = this;
      return send.apply(this, args);
    };
  });
  await ready(page);
  await page.evaluate(() => window.currentWorker.dispatchEvent(new Event("error", {cancelable:true})));
  await expect(page.locator("#transport-status")).toContainText("Worker failed to load", {timeout:3000});
  await expect(page.locator("#verdict")).toHaveCount(0);
  await run(page, "instance_found");
  await page.evaluate(() => window.currentWorker.dispatchEvent(new ErrorEvent("error", {message:"worker stopped", cancelable:true})));
  await expect(page.locator("#transport-status")).toContainText("Worker crashed: worker stopped");
  expect(errors).toEqual([]);
});

test("a worker loading failure is visible and Refresh choices recovers", async ({page}) => {
  await page.context().route("**/pkg/engine_bg.wasm",(route)=>route.abort(),{times:1});
  await page.goto("/");
  await expect(page.locator("#transport-status")).toContainText("WASM initialization failed");
  await page.getByRole("button",{name:"Refresh choices"}).click();
  await expect(page.locator("#run")).toBeEnabled(); await run(page,"instance_found");
});

test("nested mounts, mobile layout and keyboard run load the production bundles", async ({page}) => {
  await page.setViewportSize({width:390,height:844});
  await ready(page,"/nested/workbench/");
  expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBeTruthy();
  await page.locator(".cm-content").click(); await page.locator(".cm-content").press("ControlOrMeta+Enter");
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","instance_found");
  await page.screenshot({path:test.info().outputPath("mobile-workbench.png"),fullPage:true});
  await page.setViewportSize({width:1440,height:1000});
  await page.screenshot({path:test.info().outputPath("desktop-workbench.png"),fullPage:true});
});


test("example links select bounded catalog IDs and model switches keep pins explicit", async ({page}) => {
  await ready(page,"/nested/workbench/?example=fencing");
  await expect(page.locator("#example")).toHaveValue("fencing");
  await run(page,"holds");
  await ready(page,"/?example=not-a-catalog-id");
  await expect(page.locator("#example")).toHaveValue("startup");
  await run(page,"instance_found");
  await page.locator("#use-configuration").click();
  await page.locator("#example").selectOption("fencing");
  await expect(page.locator("#property")).toHaveValue("NoStaleWrites");
  await expect(page.locator("#pin-status")).toContainText("earlier source");
  await expect(page.locator("#run")).toBeDisabled();
  await page.locator("#clear-pin").click();
  await run(page,"holds");
});


test("rejected file input also invalidates an older asynchronous example load", async ({page}) => {
  await ready(page);
  let releaseResponse;
  const heldResponse = new Promise((resolve) => { releaseResponse = resolve; });
  await page.route("**/examples/fencing/fencing.model", async(route)=>{await heldResponse;await route.continue();});
  const requested=page.waitForRequest("**/examples/fencing/fencing.model");
  await page.locator("#example").selectOption("fencing");
  await requested;
  await page.locator("#source-file").setInputFiles({name:"oversized.model",mimeType:"text/plain",buffer:Buffer.alloc(sourceByteLimit + 1, 32)});
  await expect(page.locator("#transport-status")).toContainText("File error");
  const response = page.waitForResponse("**/examples/fencing/fencing.model");
  releaseResponse();
  await (await response).finished();
  await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  await expect(page.locator(".cm-content")).toContainText("model Startup");
  await expect(page.locator("#property")).toHaveValue("HasDependency");
  await run(page,"instance_found");
});

// Bound each test independently: all native fixtures must run, but the total
// fixture count must not compete for one 60-second test deadline on slower hosts.
const parityFixturePath = path.join(root,"target/browser-native-fixtures.json");
const parityFixtures = fs.existsSync(parityFixturePath) ? JSON.parse(fs.readFileSync(parityFixturePath,"utf8")) : [];
if (!Array.isArray(parityFixtures)) throw new Error("native fixtures must be an array");
test.describe("production browser Worker matches all native wire fixtures", () => {
  test.skip(!fs.existsSync(parityFixturePath),"Run mise run web:test to generate native fixtures");
  for (let first = 0; first < Math.max(parityFixtures.length, 1); first += 10) {
    const fixtures = parityFixtures.slice(first, first + 10);
    test(`native wire fixtures ${first} through ${first + fixtures.length - 1}`, async ({page}) => {
      expect(Array.isArray(parityFixtures), "native fixtures must be an array").toBe(true);
      expect(parityFixtures.length, "native fixtures must be nonempty").toBeGreaterThan(0);
      expect(fixtures.length, "each parity group must exercise fixtures").toBeGreaterThan(0);
  await ready(page);
  for (const [offset,fixture] of fixtures.entries()) {
    const index = first + offset;
    const actual=await page.evaluate(async(request)=>{
      const worker=new Worker("./pkg/engine-worker.js",{type:"module"});
      return await new Promise((resolve,reject)=>{
        const timer=setTimeout(()=>{worker.terminate();reject(new Error("native parity timeout"));},30_000);
        worker.onerror=(event)=>{clearTimeout(timer);worker.terminate();reject(new Error(event.message));};
        worker.onmessage=(event)=>{const message=JSON.parse(event.data);if(message.type==="result"){clearTimeout(timer);worker.terminate();resolve(JSON.parse(message.response));}else if(message.type==="error"){clearTimeout(timer);worker.terminate();reject(new Error(message.message));}};
        worker.postMessage(JSON.stringify({id:"1",revision:"1",request}));
      });
    },fixture.request);
    expect(actual,`native/browser fixture ${index}`).toEqual(fixture.expected);
  }
    });
  }
});

test.describe("shared example guides explain selected questions", () => {
  for (const entry of catalog) {
    test(`${entry.id} scenarios and properties`, async ({page}) => {
      await ready(page);
      await expect(page.locator("#query-explanation")).toContainText("Configuration search:");
    await example(page,entry.id);
    await expect(page.locator(".guide-purpose")).toHaveText(entry.guide.purpose);
    await expect(page.locator("#scenario-explanation")).toContainText(entry.guide.scenarios.find((item)=>item.name===entry.scenario).explanation);
    await expect(page.locator("#property-explanation")).toContainText(entry.guide.properties.find((item)=>item.name===entry.property).explanation);
    await expect(page.locator(".guide-sections details")).toHaveCount(6);
    const scenarios=await page.locator("#scenario option").evaluateAll((options)=>options.map((option)=>option.value).filter(Boolean));
    for (const scenario of scenarios) {
      await page.locator("#scenario").selectOption(scenario);
      const scenarioGuide=entry.guide.scenarios.find((item)=>item.name===scenario);
      expect(scenarioGuide,`${entry.id}/${scenario} guide`).toBeTruthy();
      await expect(page.locator("#scenario-explanation")).toContainText(scenarioGuide.explanation);
      const properties=await page.locator("#property option").evaluateAll((options)=>options.map((option)=>option.value).filter(Boolean));
      for (const property of properties) {
        await page.locator("#property").selectOption(property);
        const propertyGuide=entry.guide.properties.find((item)=>item.name===property);
        expect(propertyGuide,`${entry.id}/${scenario}/${property} guide`).toBeTruthy();
        await expect(page.locator("#property-explanation")).toContainText(propertyGuide.explanation);
      }
    }

    });
  }
});

test("guide evidence interpretation, mobile layout and edited sources", async ({page}) => {
  await ready(page);
  await example(page,"fair-lock");
  await expect(page.locator("#query-explanation")).toContainText("lasso");
  await page.locator("#property").selectOption("MutualExclusion");
  await expect(page.locator("#query-explanation")).toContainText("Invariant:");
  await expect(page.locator("#property-explanation")).toContainText("at most one Critical");
  await page.locator("#property").selectOption("NoStarvation");
  await page.locator("#scenario").selectOption("Strong");
  await expect(page.locator("#scenario-explanation")).toContainText("infinitely many acquisition opportunities");
  await run(page,"holds");
  await expect(page.locator("#evidence-interpretation")).toHaveText(catalog.find((item)=>item.id==="fair-lock").guide.outcomes.exhausted);
  await page.locator("#scenario").selectOption("Weak");
  await run(page,"violation");
  await page.locator("#replay").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
  await expect(page.locator("#evidence-interpretation")).toContainText("Use a separate check to explore other executions.");
  await page.setViewportSize({width:390,height:844});
  await page.getByText("1. What is represented as state?",{exact:true}).click();
  await page.locator(".model-guide").screenshot({path:test.info().outputPath("mobile-guide.png")});
  expect(await page.evaluate(()=>document.documentElement.scrollWidth<=window.innerWidth)).toBe(true);
  await page.locator(".cm-content").fill("model Empty { predicate Yes = true scenario S {} find instance Yes in S }");
  await expect(page.locator(".guide-purpose")).toHaveCount(0);
  await expect(page.locator(".model-guide")).toContainText("deliberately simplified");
});

test("CRLF imports keep raw source identity and map real engine diagnostics into the normalized editor", async ({page}) => {
  await ready(page);
  for (const ending of ["\r\n", "\r"]) {
    // The Unicode comment ends with LF even for the standalone-CR control:
    // the DSL's comment terminator need not share CodeMirror's line splitting.
    const raw="model Unicode {\n // é🦀\n"+[
      " var x: Bool", " init { x == false }", " invariant Safe = missing",
      " scenario S {}", " check Safe in S", "}",
    ].join(ending);
    await openSource(page,raw);
    const saved=page.waitForEvent("download");
    await page.getByRole("button",{name:"Save source",exact:true}).click();
    expect(fs.readFileSync(await (await saved).path(),"utf8")).toBe(raw);
    await page.locator("#run").click();
    await expect(page.locator("#engine-error")).toContainText("missing");
    const marker=page.locator(".cm-lintRange-error");
    await expect(marker).toHaveText("missing");
    const positions=await marker.evaluate((element)=>{
      const line=element.closest(".cm-line");
      const content=line.closest(".cm-content");
      let preceding=0;
      for(const candidate of content.querySelectorAll(".cm-line")){
        if(candidate===line)break;
        preceding+=candidate.textContent.length+1;
      }
      const range=document.createRange();
      range.setStart(line,0);range.setEndBefore(element);
      const from=preceding+range.toString().length;
      return {from,to:from+element.textContent.length};
    });
    const normalized=raw.replace(/\r\n?/g,"\n");
    expect(positions).toEqual({from:normalized.indexOf("missing"),to:normalized.indexOf("missing")+7});
    await page.locator(".cm-content").fill(normalized.replace("missing","true"));
    await expect(marker).toHaveCount(0);
    await expect(page.locator("#run")).toBeEnabled();
    await run(page,"holds");
  }
  // Exercise the bridge freshness boundary with equal editor text but unequal
  // raw identities. A late CRLF diagnostic must not attach to an LF replacement.
  const freshness=await page.evaluate(()=>{
    const bridge=globalThis.WorkbenchEditor;
    const host=document.createElement("div");document.body.append(host);
    const raw="é🦀\r\nmissing";
    const normalized=raw.replace(/\r\n?/g,"\n");
    const handle=bridge.mount(host,raw,()=>{},()=>{});
    bridge.setText(handle,normalized);
    const start=new TextEncoder().encode(raw.slice(0,raw.indexOf("missing"))).length;
    bridge.diagnostic(handle,raw,start,start+7,"late raw-source diagnostic");
    const stale=host.querySelectorAll(".cm-lintRange-error").length;
    const currentStart=new TextEncoder().encode(normalized.slice(0,normalized.indexOf("missing"))).length;
    bridge.diagnostic(handle,normalized,currentStart,currentStart+7,"current source diagnostic");
    const current=host.querySelector(".cm-lintRange-error")?.textContent;
    bridge.destroy(handle);host.remove();return {stale,current};
  });
  expect(freshness).toEqual({stale:0,current:"missing"});
});

test("one Worker session preserves native parity across source changes and repeated queries", async ({page}) => {
  await ready(page);
  const fixtures=JSON.parse(fs.readFileSync(path.join(root,"target/browser-native-fixtures.json"),"utf8"));
  const replies=await page.evaluate(async (requests)=>{
    const worker=new Worker("./pkg/engine-worker.js",{type:"module"});
    try {
      const result=[];
      for (const [index,request] of requests.entries()) {
        const id=String(index);
        result.push(await new Promise((resolve,reject)=>{
          const timer=setTimeout(()=>reject(new Error("session parity timeout")),30_000);
          worker.onerror=(event)=>{clearTimeout(timer);reject(new Error(event.message));};
          worker.onmessage=(event)=>{
            const message=JSON.parse(event.data);
            if(message.id!==id)return;
            if(message.type==="result"){clearTimeout(timer);resolve(JSON.parse(message.response));}
            else if(message.type==="error"){clearTimeout(timer);reject(new Error(message.message));}
          };
          worker.postMessage(JSON.stringify({id,revision:id,request}));
        }));
      }
      return result;
    } finally {worker.terminate();}
  },fixtures.map((fixture)=>fixture.request));
  expect(replies).toEqual(fixtures.map((fixture)=>fixture.expected));
});

test("prepared Worker measurements separate repeated source from fresh source", async ({page},testInfo) => {
  await ready(page);
  const model=source("fair-lock").replaceAll("scope Client = {alice, bob}","scope Client = exactly 6");
  const receipt=await page.evaluate(async (source)=>{
    const worker=new Worker("./pkg/engine-worker.js",{type:"module"});
    let sequence=0;
    const check=(text)=>new Promise((resolve,reject)=>{
      const id=String(++sequence);
      const timer=setTimeout(()=>reject(new Error("Worker measurement timeout")),30_000);
      worker.onmessage=(event)=>{
        const message=JSON.parse(event.data);
        if(message.id!==id)return;
        if(message.type==="result"){clearTimeout(timer);resolve(JSON.parse(message.response));}
        else if(message.type==="error"){clearTimeout(timer);reject(new Error(message.message));}
      };
      worker.onerror=(event)=>{clearTimeout(timer);reject(new Error(event.message));};
      worker.postMessage(JSON.stringify({id,revision:id,request:JSON.stringify({operation:"check",source:text,scenario:"Strong",property:"MutualExclusion"})}));
    });
    try {
      await check(source); // Exclude WASM startup and first document preparation.
      const rows=[];
      for(const mode of ["cached","fresh"]){
        const elapsed=[];
        for(let i=0;i<30;i++){
          const text=mode==="cached"?source:source+`\n// Measurement identity ${i}\n`;
          const before=performance.now();
          const response=await check(text);
          elapsed.push(performance.now()-before);
          if(!response.ok||response.report.outcome!=="holds"||response.report.stats.states!=="256"||response.report.stats.named_edges!=="1056")throw new Error(JSON.stringify(response));
        }
        const sorted=[...elapsed].sort((a,b)=>a-b);
        rows.push({mode,samples_ms:elapsed,median_ms:(sorted[14]+sorted[15])/2});
      }
      return {measurement:"real_worker_roundtrip_ms",includes:"transport, JSON, WASM checking; fresh mode reparses unique comment identities",excludes:"initial WASM startup",states:"256",named_edges:"1056",rows};
    }finally{worker.terminate();}
  },model);
  const filename=testInfo.outputPath("prepared-worker.json");
  fs.writeFileSync(filename,JSON.stringify(receipt,null,2));
  await testInfo.attach("prepared-worker",{path:filename,contentType:"application/json"});
  expect(receipt.rows).toHaveLength(2);
});

test("dense storage Worker queries compare frozen baseline in interleaved groups", async ({page,browser},testInfo) => {
  test.skip(!process.env.WORKBENCH_BASELINE_DIST,"requires independently built frozen baseline");
  test.setTimeout(300_000);
  await ready(page);
  const identity=await browserBenchmarkIdentity(page,browser);
  const queries=[
    {id:"lock6",source:source("fair-lock").replaceAll("scope Client = {alice, bob}","scope Client = exactly 6"),scenario:"Strong",property:"MutualExclusion"},
    {id:"two-phase-commit4",source:source("two-phase-commit").replaceAll("scope RM = exactly 2","scope RM = exactly 4"),scenario:"Safe",property:"Consistent"},
    {id:"two-phase-commit3",source:source("two-phase-commit").replaceAll("scope RM = exactly 2","scope RM = exactly 3"),scenario:"Safe",property:"Consistent"},
  ];
  const receipt=await page.evaluate(async (queries)=>{
    const variants=["baseline","candidate"];
    const workers=variants.map((name)=>new Worker(name==="baseline"?"/baseline/pkg/engine-worker.js":"/pkg/engine-worker.js",{type:"module"}));
    let sequence=0;
    const check=(worker,query)=>new Promise((resolve,reject)=>{
      const id=String(++sequence);
      const timer=setTimeout(()=>reject(new Error("benchmark Worker timeout")),30_000);
      worker.onmessage=(event)=>{
        const result=JSON.parse(event.data);
        if(result.id!==id)return;
        if(result.type==="error"){clearTimeout(timer);reject(new Error(result.message));}
        else if(result.type==="result"){clearTimeout(timer);resolve(result.response);}
      };
      worker.onerror=(event)=>{clearTimeout(timer);reject(new Error(event.message));};
      worker.postMessage(JSON.stringify({id,revision:id,request:JSON.stringify({operation:"check",source:query.source,scenario:query.scenario,property:query.property})}));
    });
    // Serial round trips retain the real Worker path while amortizing the
    // millisecond timer resolution exposed by some browser engines.
    const batchSize=25;
    const rows=[];
    try {
      for(const query of queries){
        const expected=await check(workers[0],query);
        const report=JSON.parse(expected);
        if(!report.ok||report.report.outcome!=="holds")throw new Error(`benchmark query failed: ${query.id}: ${expected}`);
        if(await check(workers[1],query)!==expected)throw new Error(`baseline parity: ${query.id}`);
        for(let group=0;group<3;group++){
          const samples=[[],[]];
          const batches=[[],[]];
          for(let repetition=0;repetition<10;repetition++){
            const order=(group+repetition)%2?[1,0]:[0,1];
            for(const variant of order){
              const start=performance.now();
              for(let item=0;item<batchSize;item++){
                const actual=await check(workers[variant],query);
                if(actual!==expected)throw new Error(`response parity: ${query.id}`);
              }
              const elapsed=performance.now()-start;
              batches[variant].push(elapsed);
              samples[variant].push(elapsed/batchSize);
            }
          }
          for(let variant=0;variant<2;variant++)rows.push({query:query.id,group,variant:variants[variant],samples_ms:samples[variant],batch_elapsed_ms:batches[variant]});
        }
      }
      return {measurement:"actual_production_worker_roundtrip_ms",batch_size:batchSize,includes:"transport, JSON, WASM checking with prepared source, response parity comparison",excludes:"first WASM startup and preparation; native heap/RSS",rows};
    } finally {workers.forEach((worker)=>worker.terminate());}
  },queries);
  expect(await browserBenchmarkIdentity(page,browser)).toEqual(identity);
  receipt.identity=identity;
  const filename=testInfo.outputPath("dense-storage-worker.json");
  fs.writeFileSync(filename,JSON.stringify(receipt,null,2));
  await testInfo.attach("dense-storage-worker",{path:filename,contentType:"application/json"});
  expect(receipt.rows).toHaveLength(18);
});

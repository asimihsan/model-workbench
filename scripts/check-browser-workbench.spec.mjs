// Real production WASM, not mocked result payloads. Browser plugin not available;
// regular Playwright is the explicit repeatable Chromium/WebKit acceptance path.
import { createRequire } from "node:module";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { registerContinuationCases } from "./browser-continuation-cases.mts";
import { registerContrastCases } from "./browser-contrast-cases.mts";
import { registerEditorCases } from "./browser-editor-cases.mjs";
import { registerExampleJourneys } from "./browser-example-journeys.mts";
import { registerResultCases } from "./browser-result-cases.mts";
import { registerWitnessCases } from "./browser-witness-cases.mjs";
import { registerGroupCases } from "./browser-group-cases.mts";
import { checkBatch } from "./check-webmcp-batch.mts";
import { registerWorkerBatchCases } from "./browser-worker-batch-cases.mts";
import { registerNativeParityCases } from "./browser-native-parity-cases.mts";
import {registerWorkerBenchmarkCases} from "./browser-worker-benchmark-cases.mts";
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

registerContrastCases({test, expect, ready, example, openSource, source, registerEditorCases});
registerContinuationCases({test, expect, ready, example, openSource, source, run});
registerResultCases({test, expect, ready, example, run, registerWitnessCases});
registerGroupCases({test, expect, ready, example, advance, source, openSource, run, checkBatch});
registerWorkerBatchCases({test, expect, ready});
registerNativeParityCases({test, expect, ready});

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

registerExampleJourneys({test, expect, ready, example, run, source, openSource});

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

registerWorkerBenchmarkCases({test, expect, ready, source});

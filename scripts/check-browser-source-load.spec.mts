import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { join } from "node:path";
import { createRequire } from "node:module";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {DescribeRequest} from "@workbench/describe-request";
import { registerRecordingSourceCases } from "./browser-recording-source-cases.mts";

const require = createRequire(new URL("../crates/web/bridge/package.json", import.meta.url));
const { test, expect }: typeof playwright = require("@playwright/test");

const describeOperation = "describe" satisfies DescribeRequest["operation"];

declare global {
  interface Window {
    renderFinished?: boolean;
    choiceRefresh: {
      hold(): void;
      held(): number;
      sources(): DescribeRequest["source"][];
      operations(): string[];
      release(): void;
    };
  }
}

// Hold the Rust edit debounce without affecting UI rendering, fetches, or Worker timers.
function holdEditDebounce(initiallyHeld: boolean): string {
  return `(function holdEditDebounce(initiallyHeld) {
  const schedule = window.setTimeout.bind(window);
  const cancel = window.clearTimeout.bind(window);
  const held = new Map();
  const descriptions = [];
  const operations = [];
  let holding = initiallyHeld;
  window.setTimeout = (callback, delay, ...args) => {
    // Identify the callback itself. An editor timer may have a WASM caller
    // anywhere on its stack. The pinned wasm-bindgen marks Rust closures.
    if (!holding || delay !== 500 || typeof callback?._wbg_cb_unref !== "function") {
      return schedule(callback, delay, ...args);
    }
    const id = schedule(() => {}, 60_000);
    held.set(id, () => callback(...args));
    return id;
  };
  window.clearTimeout = (id) => {
    held.delete(id);
    cancel(id);
  };
  const post = Worker.prototype.postMessage;
  Worker.prototype.postMessage = function (message, ...args) {
    if (typeof message === "string") {
      const request = JSON.parse(JSON.parse(message).request);
      operations.push(request.operation);
      if (request.operation === "${describeOperation}") descriptions.push(request.source);
    }
    return post.call(this, message, ...args);
  };
  window.choiceRefresh = {
    hold() { holding = true; },
    held: () => held.size,
    sources: () => [...descriptions],
    operations: () => [...operations],
    release() {
      for (const [id, callback] of held) {
        held.delete(id);
        cancel(id);
        callback();
      }
    },
  };
})(${JSON.stringify(initiallyHeld)});`;
}

test("editor run shortcut leaves pending policy refresh intact", async ({ page }) => {
  await page.addInitScript(holdEditDebounce(true));
  await page.goto("?example=rollback");
  await page.locator("#scenario").selectOption("reorderable");
  await page.locator("#property").selectOption("ConvergedWhenQuiescent");
  await page.locator("#compare-heading").click();
  const choices = page.locator("#compare-variables");
  for (const name of ["running", "intent"]) {
    await choices.getByRole("button", {name, exact:true}).click();
  }
  const settings = page.locator("#scenario-settings");
  await settings.getByRole("button", {name:"order = Reorderable"}).click();
  // A UI callback nested under a WASM frame may schedule its own 500 ms timer.
  await page.evaluate(function wasmEditorRender() {
    window.setTimeout(() => { window.renderFinished = true; }, 500);
  });
  await page.locator("#apply-binding").click();
  await expect(page.locator("#run")).toBeDisabled();
  await expect(page.locator(".cm-content")).toBeFocused();
  await page.keyboard.press("ControlOrMeta+Enter");
  await expect.poll(() => page.evaluate(() => window.renderFinished)).toBe(true);
  expect(await page.evaluate(() => window.choiceRefresh.held())).toBe(1);
  expect(await page.evaluate(() => window.choiceRefresh.operations())).toEqual([describeOperation]);
  await page.evaluate(() => window.choiceRefresh.release());
  await expect(settings).toContainText("order = Fifo");
  await expect(choices.locator("[aria-pressed=true]")).toHaveCount(2);
  await page.locator(".cm-content").focus();
  await page.keyboard.press("ControlOrMeta+Enter");
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "holds");
});

test("catalog and exact local source populate choices without waiting for typing", async ({ page }) => {
  await page.addInitScript(holdEditDebounce(true));
  await page.goto("?example=order-delivery");
  await expect(page.locator("#example")).toHaveValue("order-delivery");
  await expect(page.locator("#run")).toBeEnabled();
  const before = await page.evaluate(() => window.choiceRefresh.sources());
  expect(before).toHaveLength(1);
  expect(await page.evaluate(() => window.choiceRefresh.held())).toBe(0);

  const uploaded = "model Uploaded {\r\n predicate Valid = true\r\n scenario Imported {}\r\n find instance Valid in Imported\r\n}\r\n";
  await page.locator("#source-file").setInputFiles({
    name: "test.model", mimeType: "text/plain", buffer: Buffer.from(uploaded),
  });
  await expect(page.locator("#scenario")).toHaveValue("Imported");
  await expect(page.locator("#property")).toHaveValue("Valid");
  await expect(page.locator("#run")).toBeEnabled();
  expect(await page.evaluate(() => window.choiceRefresh.sources())).toEqual([...before, uploaded]);
  expect(await page.evaluate(() => window.choiceRefresh.operations())).toEqual([describeOperation, describeOperation]);
  expect(await page.evaluate(() => window.choiceRefresh.held())).toBe(0);
});

test("opening a model rejects invalid UTF-8 and preserves a valid file's leading BOM", async ({ page }) => {
  await page.addInitScript(holdEditDebounce(true));
  await page.goto("?example=order-delivery");
  await expect(page.locator("#run")).toBeEnabled();
  const before = await page.evaluate(() => window.choiceRefresh.sources());
  const source = "model Uploaded {\r\n predicate Valid = true\r\n scenario Imported {}\r\n find instance Valid in Imported\r\n}\r\n";
  const picker = page.locator("#source-file");
  await picker.setInputFiles({
    name: "bad.model", mimeType: "text/plain",
    buffer: Buffer.concat([Buffer.from(source + "// "), Buffer.from([255])]),
  });
  await expect(page.locator("#transport-status")).toHaveText("File error: Model file is not valid UTF-8.");
  await expect(page.locator(".cm-content")).toContainText("model OrderDelivery");
  await expect(page.locator("#run")).toBeEnabled();
  expect(await page.evaluate(() => window.choiceRefresh.sources())).toEqual(before);

  const withBom = "\ufeff" + source;
  await picker.setInputFiles({
    name: "bom.model", mimeType: "text/plain", buffer: Buffer.from(withBom),
  });
  await expect.poll(() => page.evaluate(() => window.choiceRefresh.sources())).toEqual([...before, withBom]);
});

test("typing requests one description for the final source after the debounce", async ({ page }) => {
  await page.addInitScript(holdEditDebounce(false));
  await page.goto("?example=order-delivery");
  await expect(page.locator("#run")).toBeEnabled();
  const [initial] = await page.evaluate(() => window.choiceRefresh.sources());
  await page.evaluate(() => window.choiceRefresh.hold());
  const editor = page.locator(".cm-content");
  await editor.press("Control+End");
  await page.keyboard.insertText("\n// first edit");
  await expect.poll(() => page.evaluate(() => window.choiceRefresh.held())).toBe(1);
  await page.keyboard.insertText("\n// second edit");
  await expect(page.locator(".cm-content")).toContainText("// second edit");
  await expect.poll(() => page.evaluate(() => window.choiceRefresh.held())).toBe(1);
  expect(await page.evaluate(() => window.choiceRefresh.sources())).toEqual([initial]);
  await expect(page.locator("#run")).toBeDisabled();
  await page.evaluate(() => window.choiceRefresh.release());
  await expect(page.locator("#run")).toBeEnabled();
  const descriptions = await page.evaluate(() => window.choiceRefresh.sources());
  expect(descriptions).toHaveLength(2);
  expect(descriptions[0]).toBe(initial);
  assert(initial !== undefined && descriptions[1] !== undefined);
  expect(descriptions[1].trimEnd()).toBe(`${initial.trimEnd()}\n// first edit\n// second edit`);
});

test("quality report selects its exact source range and becomes stale after edits", async ({ page }) => {
  await page.addInitScript(holdEditDebounce(true));
  await page.goto("?example=order-delivery");
  await expect(page.locator("#run")).toBeEnabled();
  const condition = "true implies true";
  const source = `// résumé\r\nmodel Branches {\r\n init { true }\r\n invariant Safe = ${condition}\r\n scenario S {}\r\n check Safe in S\r\n}\r\n`;
  await page.locator("#source-file").setInputFiles({
    name: "branch.model", mimeType: "text/plain", buffer: Buffer.from(source),
  });
  await expect(page.locator("#property")).toHaveValue("Safe");
  await expect(page.locator("#run")).toBeEnabled();
  await page.locator("#run").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "holds");


  const start = Buffer.byteLength(source.slice(0, source.indexOf(condition)));
  // Build this saved-report control independently from the product coverage reader.
  const probe = {
    id: "antecedent", kind: "branch", scenario: "S", property: "Safe",
    status: "cutoff",
    diagnostic: { kind: "cutoff", message: "Work limit reached", span: null } as {kind: string; message: string; span: null} | null,
    expect: { kind: "holds_with_visited_arms", arms: [1] }, judgement: "unresolved", reason: "cutoff" as string | null,
    evidence: {
      work: "2", work_is_lower_bound: false,
      selection: { model: "Branches", scenario: "S", property: "Safe", scope: {}, bindings: [] },
      result: { verdict: "cutoff", states: "1" },
      branches: { start, end: start + Buffer.byteLength(condition), arm_count: 2, entered_arms: [1], exhaustive: false },
    },
  };
  const report = {
    schema: "model-workbench/quality/v3",
    source_sha256: createHash("sha256").update(source).digest("hex"),
    engine: { version: "0.1.0", revision: null },
    status: "cutoff", work: "2", work_limit: "2", work_is_lower_bound: false,
    probes: [probe],
  };
  const upload = async (data: typeof report) => page.locator("#coverage-report-file").setInputFiles({
    name: "quality.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(data)),
  });
  await upload(report);
  const coverage = page.getByRole("region", { name: "Branch coverage" });
  await expect(coverage).toContainText("Work limit reached");
  await expect(coverage).toContainText("Arms unobserved in this check 0.");
  await expect(coverage).not.toContainText("Reported unreachable arms");
  await page.locator("#run-coverage").click();
  const live = page.locator("#live-coverage");
  await expect(live).toContainText("Holds");
  const show = {name:"Show condition in source"};
  const saved = coverage.locator("li").filter({hasText:"antecedent"});
  await live.getByRole("button",show).click();
  const back = page.getByRole("button",{name:"Back to coverage",exact:true});
  await expect(back).toBeVisible();
  await saved.getByRole("button",show).click();
  await page.keyboard.press("Alt+Enter");
  await expect(saved).toBeFocused({timeout:2500});
  await live.getByRole("button",show).click();
  await back.click();
  await expect(live.locator("li").filter({hasText:"Show condition in source"})).toBeFocused();
  await saved.getByRole("button",show).click();
  await upload({ ...report, source_sha256: "0".repeat(64) });
  await expect(page.locator("#coverage-status")).toContainText("different model source");
  await expect(back).toHaveCount(0);
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "holds");
  await expect(page.locator("#stale-result")).toHaveCount(0);
  await expect(saved.getByRole("button",show)).toHaveCount(0);

  report.status = "complete";
  probe.status = "complete";
  probe.diagnostic = null;
  probe.judgement = "unmet";
  probe.reason = "violation";
  probe.evidence.result.verdict = "violation";
  await upload(report);
  await expect(coverage).toContainText("Saved verdict · violation");
  await expect(coverage).not.toContainText("Reported unreachable arms");
  probe.evidence.result.verdict = "holds";
  probe.evidence.branches.exhaustive = true;
  probe.judgement = "met";
  probe.reason = null;
  await upload(report);
  await expect(coverage).toContainText("Reported unreachable arms 0.");
  await expect(page.locator("#run")).toBeEnabled();
  await saved.getByRole("button",show).click();
  const editor = page.locator(".cm-content");
  await expect(editor).toBeFocused();
  await page.keyboard.insertText("false");
  await expect(editor).toContainText("invariant Safe = false");
  await expect(coverage).toContainText("earlier editor source");
  await expect(saved.getByRole("button",show)).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => window.choiceRefresh.held())).toBe(1);
  await upload(report);
  await expect(page.locator("#coverage-status")).toContainText("different model source");
  expect(await page.evaluate(() => window.choiceRefresh.held())).toBe(1);
  await page.evaluate(() => window.choiceRefresh.release());
  await expect(page.locator("#run")).toBeEnabled();
});

test("open a native quality report for the blocked Rollback example", async ({ page }) => {
  const fixture = process.env["WORKBENCH_BROWSER_QUALITY_FIXTURE"];
  assert(fixture, "Run mise run check:browser to generate the native quality fixture");
  await page.goto("?example=rollback");
  await expect(page.locator("#run")).toBeEnabled();
  await page.locator("#source-file").setInputFiles(join(fixture, "blocked.model"));
  await expect(page.locator("#property")).toHaveValue("ConvergedWhenQuiescent");
  await expect(page.locator("#run")).toBeEnabled();
  await page.locator("#coverage-report-file").setInputFiles(join(fixture, "quality.json"));
  const coverage = page.getByRole("region", { name: "Branch coverage" });
  await expect(coverage).toContainText("ConvergedWhenQuiescent in fifo");
  await expect(coverage).toContainText("Saved verdict · holds");
  await expect(coverage).toContainText("Observed arms 0. Reported unreachable arms 1.");
  await coverage.getByRole("button", { name: "Show condition in source" }).click();
  await expect(page.locator(".cm-content")).toBeFocused();
  await page.keyboard.insertText("true");
  await expect(page.locator(".cm-content")).toContainText("invariant ConvergedWhenQuiescent = true");
  await expect(coverage).toContainText("earlier editor source");
});

registerRecordingSourceCases({test, expect});

test("recording controls leave a pending source refresh intact", async ({page})=>{
  await page.addInitScript(holdEditDebounce(true));
  await page.goto("?example=durable-inbox");
  const sample=page.getByRole("button",{name:"Check A · Safe",exact:true});
  const check=page.locator("#check-recording");
  await expect(page.locator("#run")).toBeEnabled();
  await sample.click();
  await expect(check).toBeEnabled();
  await page.locator(".cm-content").press("Control+End");
  await page.keyboard.insertText("\n// review marker");
  await expect.poll(()=>page.evaluate(()=>window.choiceRefresh.held())).toBe(1);
  await expect(check).toBeDisabled({timeout:1500});
  await page.locator(".cm-content").press("Control+z");
  await expect(sample).toBeDisabled();
  await page.evaluate(()=>window.choiceRefresh.release());
  await expect(sample).toBeEnabled();
  await expect(page.locator("#run")).toBeEnabled();
  expect(await page.evaluate(()=>window.choiceRefresh.operations().at(-1))).toBe(describeOperation);
});

test("undo stays in the current model after opening another source", async ({ page }) => {
  await page.addInitScript(holdEditDebounce(true));
  await page.goto("?example=rollback");
  await expect(page.locator("#run")).toBeEnabled();
  const editor = page.locator(".cm-content");
  await editor.focus();
  await page.keyboard.press("Control+Home");
  await page.keyboard.insertText("// previous draft\n");
  await expect(editor).toContainText("previous draft");
  const next = "model Next { predicate Valid = true scenario Imported {} find instance Valid in Imported }";
  await page.locator("#source-file").setInputFiles({
    name:"next.model", mimeType:"text/plain", buffer:Buffer.from(next),
  });
  await expect(page.locator("#scenario")).toHaveValue("Imported");
  await editor.focus();
  await page.keyboard.press("Control+Home");
  await page.keyboard.insertText("// local edit\n");
  await expect(editor).toContainText("local edit");
  await page.keyboard.press("Control+z");
  expect(await editor.innerText()).toBe(next);
  await page.keyboard.press("Control+z");
  expect(await editor.innerText()).toBe(next);
  await page.keyboard.press("Control+Shift+z");
  await expect(editor).toContainText("local edit");

  // Opening a different file with identical text is still a new document.
  const same = "// local edit\n" + next;
  await page.locator("#source-file").setInputFiles({
    name:"copy.model", mimeType:"text/plain", buffer:Buffer.from(same),
  });
  await expect.poll(()=>page.evaluate(()=>window.choiceRefresh.sources().at(-1))).toBe(same);
  await editor.focus();
  await page.keyboard.press("Control+z");
  await expect(editor).toContainText("local edit");
});

import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import fs from "node:fs/promises";
import path from "node:path";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type { Page } from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type { ContrastReply } from "@workbench/contrast-reply";
import type { ContrastRequest } from "@workbench/contrast-request";
import type { InvariantCoverageReply } from "@workbench/invariant-coverage-reply";
import type { OrdinaryCheckReply } from "@workbench/ordinary-check-reply";
import type { ReplayReply } from "@workbench/replay-reply";
import type { WorkerRequest } from "@workbench/worker-request";
import { tracePayload } from "./browser-saved-artifacts.mts";

type Expect = typeof playwright.expect;
type LessonReply = OrdinaryCheckReply | ReplayReply | ContrastReply | InvariantCoverageReply;
type LessonReport = Extract<LessonReply, { ok: true }>["report"];

declare global {
  interface Window {
    rollbackCopiedMarkdown?: string;
  }
}

async function lessonReply(page: Page): Promise<LessonReply> {
  const text = await page.locator("#lesson-evidence").textContent();
  assert(text, "Missing Rollback lesson evidence");
  return JSON.parse(text);
}

async function lessonReport<Kind extends LessonReport["kind"]>(
  page: Page, kind: Kind,
): Promise<Extract<LessonReport, { kind: Kind }>> {
  const reply = await lessonReply(page);
  assert(reply.ok && reply.report.kind === kind, `Expected Rollback ${kind} report`);
  return reply.report as Extract<LessonReport, { kind: Kind }>;
}

export async function rollbackLesson(
  page: Page, expect: Expect, root: string, dist: string, noOverflow: (page: Page) => Promise<void>,
) {
  const run = page.locator("#lesson-run");
  const output = page.locator("#lesson-result");
  const result = async <Kind extends LessonReport["kind"]>(label: string, expected: string, kind: Kind) => {
    await expect(run).toHaveText(label);
    await run.click();
    await expect(output).toContainText(expected);
    await noOverflow(page);
    return lessonReport(page, kind);
  };
  const copy = page.getByRole("button",{name:"Copy to Markdown",exact:true});
  const preview = page.locator(".page-copy details");
  const manual = page.getByRole("textbox",{name:"Markdown for manual copying"});
  await page.evaluate(() => {
    Object.defineProperty(navigator,"clipboard",{configurable:true,value:{
      writeText:async (text: string) => { window.rollbackCopiedMarkdown = text; }
    }});
  });
  const markdown = await fs.readFile(path.join(dist,"docs/models/rollback/index.md"),"utf8");
  await expect(copy).toBeEnabled();
  await copy.press("Enter");
  await expect(page.locator(".page-copy [role=status]")).toHaveText("Markdown copied.");
  assert.equal(await page.evaluate(() => window.rollbackCopiedMarkdown),markdown);
  const model = "examples/rollback/rollback.model";
  const original = await fs.readFile(path.join(root, model), "utf8");
  assert.equal(await fs.readFile(path.join(dist, model), "utf8"), original);
  await expect(page.locator("#lesson-source")).toHaveValue(original);
  const small = page.locator("#lesson-small");
  await small.check();
  await run.click();
  await expect(output).toContainText("unresolved");
  const cutoff = await lessonReply(page);
  if (cutoff.ok) {
    assert(cutoff.report.kind === "check");
    assert.equal(cutoff.report.outcome, "cutoff");
  } else {
    assert.equal(cutoff.error.kind, "cutoff");
  }
  await expect(run).toHaveText("Run the check");
  await expect(page.locator("#lesson-download")).toBeHidden();
  await expect(preview).toContainText("unresolved");
  await small.uncheck();
  await expect(preview).toBeHidden();
  await expect(page.locator("#lesson-evidence")).toBeEmpty();
  const first = await result("Run the check", "4. deliver(Upgrade)", "check");
  await expect(output).toContainText("Operator requested V1. Device runs V2.");
  await expect(page.locator("#lesson-download")).toBeVisible();
  assert.equal(first.outcome, "violation");
  assert(first.trace);
  assert.equal(tracePayload(first.trace)["source_sha256"], createHash("sha256").update(original).digest("hex"));
  assert.equal(first.stats.states, "8");
  const replay = await result("Replay the trace", "Replay verified", "replay");
  assert.deepEqual(replay.witness, first.witness);
  const comparison = await result("Try FIFO", "blocked at call 3", "contrast");
  await expect(output).toContainText("3. deliver(RollbackCommand)");
  assert.equal(comparison.baseline.origin, "supplied");
  assert.equal(comparison.baseline.replay?.trace, first.trace);
  const working = await result("Check FIFO", "holds · 6 states", "invariant_coverage_v1");
  assert(working.branches.status === "observed");
  assert.deepEqual(working.branches.sites[0]?.entered, [true,true]);
  await expect(output).toContainText("Quiescent was both false and true");
  await result("Find an empty queue", "found", "check");
  const blocked = await result("Disable delivery and check", "holds · 3 states", "invariant_coverage_v1");
  assert(blocked.branches.status === "observed");
  assert.deepEqual(blocked.branches.sites[0]?.entered, [true,false]);
  await expect(output).toContainText("The convergence guarantee was never exercised");
  await expect(page.locator("#lesson-download")).toBeHidden();
  await result("Check completion again", "unreachable", "check");
  await result("Restore delivery and check", "found", "check");
  await expect(run).toBeHidden();
  await preview.locator("summary").click();
  await preview.getByRole("button",{name:"Copy with guided results",exact:true}).click();
  await expect(preview.locator("[aria-live]")).toHaveText("Copied with guided results.");
  const observed = await page.evaluate(() => window.rollbackCopiedMarkdown);
  assert(typeof observed === "string" && observed.startsWith(markdown));
  const extra = observed.slice(markdown.length);
  await preview.getByRole("button",{name:"Copy results only",exact:true}).click();
  await expect(preview.locator("[aria-live]")).toHaveText("Results copied.");
  assert.equal(await page.evaluate(() => window.rollbackCopiedMarkdown),extra);
  assert.equal(extra.match(/^### /gm)?.length,8);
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

export async function revealAnswer(page: Page, expect: Expect, phrase: string) {
  const answer = page.locator("article details").filter({hasText: phrase});
  const paragraph = answer.locator("p").filter({hasText: phrase});
  await expect(paragraph).toHaveCount(1);
  await expect(paragraph).toBeHidden();
  await answer.locator("summary").click();
  await expect(paragraph).toBeVisible();
  await answer.locator("summary").click();
}

export async function replayEditedLesson(page: Page, expect: Expect, origin: string, mount: string) {
  await page.goto(origin + mount + "docs/getting-started/");
  await revealAnswer(page, expect, "The FIFO check holds");
  await page.locator("article").getByRole("link", {name: "Can an upgrade undo a rollback?", exact: true}).click();
  await expect(page).toHaveURL(origin + mount + "docs/models/rollback/");
  await page.locator("#lesson-code summary").click();
  const source = page.locator("#lesson-source");
  const original = await source.inputValue();
  const edited = "// Δ — rack 2\n" + original;
  await source.fill(edited);
  await page.locator("#lesson-run").click();
  await expect(page.locator("#lesson-result")).toContainText("violation");
  async function download(id: string, name: string, mimeType: string) {
    const ready = page.waitForEvent("download");
    await page.locator(id).click();
    const file = await ready;
    assert.equal(file.suggestedFilename(), name);
    return {name, mimeType, buffer: await fs.readFile(await file.path())};
  }
  const model = await download("#lesson-model", "rollback.model", "text/plain");
  const trace = await download("#lesson-download", "rollback.trace.json", "application/json");
  assert.equal(model.buffer.toString(), edited);
  const report = await lessonReport(page, "check");
  assert.equal(trace.buffer.toString(), report.trace);
  await page.locator("#rollback-lesson a").click();
  await page.getByRole("link", {name: "browser workbench", exact: true}).click();
  await expect(page).toHaveURL(origin + mount + "workbench/");
  await expect(page.locator("#run")).toBeEnabled();
  for (const buffer of [Buffer.from(original), model.buffer]) {
    await page.locator("#source-file").setInputFiles({...model, buffer});
    await expect(page.locator(".cm-content")).toContainText(buffer.toString().split("\n", 1)[0] ?? "");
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

export async function partialContrast(page: Page, expect: Expect, work: string) {
  // Let the engine finish the path assessment but run short in the FIFO search.
  await page.evaluate(limit => {
    const send = Worker.prototype.postMessage;
    Worker.prototype.postMessage = function(data) {
      const envelope: WorkerRequest = JSON.parse(data);
      const request: ContrastRequest = JSON.parse(envelope.request);
      if (request.operation === "contrast") {
        Worker.prototype.postMessage = send;
        const limited: ContrastRequest = {...request, work_limit: limit};
        envelope.request = JSON.stringify(limited);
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
  const report = await lessonReport(page, "contrast");
  assert.equal(report.status, "cutoff");
  assert.equal(report.alternative.search_status, "cutoff");
  const summary = page.locator(".page-copy details pre");
  await expect(summary).toContainText("comparison remains unresolved");
  await expect(summary).not.toContainText("holds ·");
  await expect(summary).toContainText("Replay verified");
  const assessment = report.assessment;
  assert("path" in assessment && assessment.path);
  assert.equal(assessment.path.blocked_step?.call, 3);
  await expect(run).toHaveText("Try FIFO");
  await run.click();
  await expect(run).toHaveText("Check FIFO");
  await expect(summary).not.toContainText("comparison remains unresolved");
}

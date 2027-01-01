import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import fs from "node:fs/promises";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {BrowserContext, Locator, Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckRequest} from "@workbench/check-request";
import {tracePayload} from "./browser-saved-artifacts.mts";

type ReplyMutation = "frame" | "report";

declare global {
  interface Window {
    rollbackReplyMutation?: ReplyMutation | undefined;
    changedRollbackReply?: boolean;
    staleWorkspaceHasTrace?: boolean;
    sendStaleWorkspaceTrace?: (() => void) | undefined;
    releaseWorkspaceDigest?: () => void;
    releaseWorkspaceFile?: () => void;
  }
}

function fields(value: unknown): Record<string, unknown> {
  assert(value && typeof value === "object" && !Array.isArray(value), "Expected Rollback evidence");
  return value as Record<string, unknown>;
}

async function workspaceReport(locator: Locator): Promise<Record<string, unknown>> {
  const text = await locator.textContent();
  assert(text, "Missing Rollback workspace evidence");
  return fields(fields(JSON.parse(text))["report"]);
}

function traceText(report: Record<string, unknown>): string {
  const trace = report["trace"];
  assert(typeof trace === "string" && trace, "Missing Rollback trace");
  return trace;
}

export async function exploreRollbackWorkspace(page: Page, expect: typeof playwright.expect) {
  await page.locator("#lesson-workspace > summary").click();
  const operation = page.locator("#workspace-operation");
  const command = page.locator("#workspace-command");
  const run = page.locator("#workspace-run");
  const result = page.locator("#workspace-result");
  const evidence = page.locator("#workspace-evidence");
  const work = page.locator("#workspace-work");
  const ordinaryWork = await work.inputValue();
  await operation.selectOption("replay");
  await expect(run).toBeDisabled();
  await expect(page.locator("#workspace-input-status")).toContainText("save a trace");
  await operation.selectOption("check");
  await work.fill("1; pwd");
  await expect(run).toBeDisabled();
  await expect(command).toHaveValue("");
  await work.fill("0");
  await run.click();
  await expect(result).toContainText("unresolved");
  await expect(page.locator("#workspace-download")).toBeHidden();
  await work.fill(ordinaryWork);
  await expect(command).toHaveValue(
    "model-workbench check rollback.model --scenario reorderable --property ConvergedWhenQuiescent "
      + "--solver exhaustive --work-limit " + ordinaryWork + " --trace rollback.trace.json"
  );
  await run.click();
  await expect(result).toContainText("violation");
  await expect(result).toContainText("Saved the execution.");
  await expect(page.locator("#workspace-download")).toBeVisible();
  const original = await workspaceReport(evidence);
  await expect(command).not.toHaveValue(/--trace/);
  await page.locator("#workspace-property").fill("Quiescent");
  await run.click();
  await expect(result).toContainText("found");
  await expect(result).toContainText("Kept the saved trace.");
  await operation.selectOption("replay");
  await expect(command).toHaveValue("model-workbench replay rollback.model rollback.trace.json --work-limit " + ordinaryWork);
  await run.click();
  await expect(result).toContainText("Replay verified");
  assert.deepEqual((await workspaceReport(evidence))["witness"], original["witness"]);
  await operation.selectOption("contrast");
  await expect(command).toHaveValue(/--baseline reorderable --alternative fifo --property ConvergedWhenQuiescent/);
  await run.click();
  await expect(result).toContainText("Saved execution · blocked");
  await expect(result).toContainText("Independent fifo check · holds");
  const baseline = fields((await workspaceReport(evidence))["baseline"]);
  assert.equal(traceText(fields(baseline["replay"])), traceText(original));
  if (await page.locator("#lesson-code").getAttribute("open") === null) {
    await page.locator("#lesson-code summary").click();
  }
  const editor = page.locator("#lesson-source");
  await editor.fill("// changed scope investigation\n" + await editor.inputValue());
  await expect(run).toBeDisabled();
  await expect(evidence).toBeEmpty();
  await expect(page.locator("#workspace-download")).toBeHidden();
  await operation.selectOption("check");
  await run.click();
  await expect(result).toContainText("Saved the execution.");
  const edited = await workspaceReport(evidence);
  assert.equal(tracePayload(traceText(edited))["source_sha256"],
    createHash("sha256").update(await editor.inputValue()).digest("hex"));
  await page.locator("#lesson-reset").click();
  await expect(operation).toHaveValue("check");
}

export async function rejectUnexpectedRollbackFields(context: BrowserContext, url: string, expect: typeof playwright.expect) {
  const page = await context.newPage();
  try {
    await page.addInitScript(`(() => {
      const NativeWorker = window.Worker;
      window.Worker = class extends NativeWorker {
        constructor(...args) {
          super(...args);
          this.addEventListener("message", event => {
            if (!event.isTrusted || !window.rollbackReplyMutation) return;
            const frame = JSON.parse(event.data);
            if (frame.type !== "result") return;
            const reply = JSON.parse(frame.response);
            if (!reply.ok || typeof reply.report.trace !== "string") return;
            if (window.rollbackReplyMutation === "frame") {
              frame.unexpected = true;
            } else {
              reply.report.unexpected = true;
              frame.response = JSON.stringify(reply);
            }
            window.rollbackReplyMutation = undefined;
            window.changedRollbackReply = true;
            event.stopImmediatePropagation();
            this.dispatchEvent(new MessageEvent("message", {data: JSON.stringify(frame)}));
          });
        }
      };
    })();`);
    await page.goto(url);
    const run = page.locator("#lesson-run");
    for (const mutation of ["frame", "report"] as const) {
      await page.evaluate(value => {
        window.rollbackReplyMutation = value;
        window.changedRollbackReply = false;
      }, mutation);
      await expect(run).toHaveText("Run the check");
      await run.click();
      await expect(page.locator("#lesson-result")).toContainText("Could not interpret");
      assert(await page.evaluate(() => window.changedRollbackReply));
      await expect(page.locator("#lesson-download")).toBeHidden();
    }
    await run.click();
    await expect(run).toHaveText("Replay the trace");
    await expect(page.locator("#lesson-download")).toBeVisible();
  } finally {
    await page.close();
  }
}

export async function rejectStaleWorkspaceTrace(context: BrowserContext, url: string, expect: typeof playwright.expect) {
  const page = await context.newPage();
  try {
    await page.addInitScript(() => {
      function record(value: unknown): Record<string, unknown> | undefined {
        if (!value || typeof value !== "object" || Array.isArray(value)) return undefined;
        return value as Record<string, unknown>;
      }

      const NativeWorker = window.Worker;
      window.Worker = class extends NativeWorker {
        constructor(...args: ConstructorParameters<typeof Worker>) {
          super(...args);
          this.addEventListener("message", (event: MessageEvent<unknown>) => {
            if (!event.isTrusted || typeof event.data !== "string") return;
            const message = record(JSON.parse(event.data));
            if (message?.["type"] !== "result" || typeof message["response"] !== "string") return;
            event.stopImmediatePropagation();
            const response = record(JSON.parse(message["response"]));
            window.staleWorkspaceHasTrace = response?.["ok"] === true && typeof record(response["report"])?.["trace"] === "string";
            window.sendStaleWorkspaceTrace = () => {
              this.dispatchEvent(new MessageEvent("message", {data: event.data}));
            };
          });
        }

        postMessage(data: unknown) {
          if (typeof data !== "string") throw Error("Expected a serialized Rollback Worker request");
          const envelope = record(JSON.parse(data));
          const raw = envelope?.["request"];
          if (typeof raw !== "string") throw Error("Missing Rollback Worker request");
          const request = record(JSON.parse(raw));
          if (!request || typeof request["source"] !== "string") throw Error("Missing Rollback Worker source");
          // Keep the current Worker identity. Compute a genuine trace for different source bytes.
          const source: CheckRequest["source"] = request["source"] + "\n// another source revision\n";
          window.sendStaleWorkspaceTrace = undefined;
          window.staleWorkspaceHasTrace = false;
          super.postMessage(JSON.stringify({...envelope,request:JSON.stringify({...request,source})}));
        }
      };
    });
    await page.goto(url);
    await page.locator("#lesson-code summary").click();
    const source = page.locator("#lesson-source");
    await source.fill("// source differs\n" + await source.inputValue());
    await page.locator("#lesson-workspace > summary").click();
    const result = page.locator("#workspace-result");
    await page.locator("#workspace-run").click();
    await expect(result).toHaveText("Checking…");
    await page.locator("#lesson-small").check();
    await expect(page.locator("#workspace-cancel")).toBeVisible();
    await page.waitForFunction(() => typeof window.sendStaleWorkspaceTrace === "function");
    assert(await page.evaluate(() => window.staleWorkspaceHasTrace));
    await page.evaluate(() => window.sendStaleWorkspaceTrace!());
    await expect(result).toContainText("Could not interpret");
    await expect(page.locator("#workspace-download")).toBeHidden();
    await page.locator("#workspace-run").click();
    await expect(result).toHaveText("Checking…");
    await page.waitForFunction(() => typeof window.sendStaleWorkspaceTrace === "function");
    assert(await page.evaluate(() => window.staleWorkspaceHasTrace));
    await page.locator("#workspace-cancel").click();
    await page.evaluate(() => window.sendStaleWorkspaceTrace!());
    await expect(result).toContainText("Cancelled");
    await expect(page.locator("#workspace-evidence")).toBeEmpty();
    await page.evaluate(() => {
      const digest = crypto.subtle.digest.bind(crypto.subtle);
      crypto.subtle.digest = async (...args: Parameters<SubtleCrypto["digest"]>) => {
        await new Promise<void>(resolve => { window.releaseWorkspaceDigest = resolve; });
        return digest(...args);
      };
    });
    await page.locator("#workspace-run").click();
    await page.waitForFunction(() => typeof window.sendStaleWorkspaceTrace === "function");
    assert(await page.evaluate(() => window.staleWorkspaceHasTrace));
    await page.evaluate(() => window.sendStaleWorkspaceTrace!());
    await expect(page.locator("#workspace-evidence")).not.toBeEmpty();
    await page.locator("#workspace-cancel").click();
    await page.evaluate(() => window.releaseWorkspaceDigest!());
    await expect(result).toContainText("Cancelled");
    await expect(page.locator("#workspace-evidence")).toBeEmpty();
  } finally {
    await page.close();
  }
}

export async function openWorkspaceModel(context: BrowserContext, url: string, expect: typeof playwright.expect) {
  const page = await context.newPage();
  try {
    await page.goto(url);
    await page.locator("#lesson-workspace > summary").click();
    const picker = page.locator("#workspace-model");
    const editor = page.locator("#lesson-source");
    const status = page.locator("#workspace-model-status");
    const bytes = Buffer.from(("// Ω\n" + await editor.inputValue()).replaceAll("\n", "\r\n"));
    await picker.setInputFiles({name: "other-device.model", mimeType: "text/plain", buffer: bytes});
    await expect(status).toContainText("Opened other-device.model.");
    await expect(page.locator("#workspace-command")).toHaveValue(/check other-device\.model/);
    await page.locator("#workspace-run").click();
    await expect(page.locator("#workspace-result")).toContainText("Saved the execution.");
    const report = await workspaceReport(page.locator("#workspace-evidence"));
    const savedTrace = traceText(report);
    const payload = tracePayload(savedTrace);
    assert.equal(payload["source_sha256"], createHash("sha256").update(bytes).digest("hex"));

    const ownModel = page.waitForEvent("download");
    await page.locator("#workspace-download-model").click();
    const model = await ownModel;
    assert.equal(model.suggestedFilename(), "other-device.model");
    assert.deepEqual(await fs.readFile(await model.path()), bytes);
    const ownTrace = page.waitForEvent("download");
    await page.locator("#workspace-download").click();
    const trace = await ownTrace;
    assert.equal(trace.suggestedFilename(), "other-device.trace.json");
    assert.equal(await fs.readFile(await trace.path(), "utf8"), savedTrace);

    await picker.setInputFiles({name: "bad.model", mimeType: "text/plain", buffer: Buffer.from([255])});
    await expect(status).toContainText("Could not read the model as UTF-8");
    await page.locator("#workspace-operation").selectOption("replay");
    await page.locator("#workspace-run").click();
    await expect(page.locator("#workspace-result")).toContainText("Replay verified");

    await page.evaluate(() => {
      const read = File.prototype.arrayBuffer;
      File.prototype.arrayBuffer = async function () {
        await new Promise<void>(resolve => { window.releaseWorkspaceFile = resolve; });
        return read.call(this);
      };
    });
    await picker.setInputFiles({name: "late.model", mimeType: "text/plain", buffer: bytes});
    await page.locator("#lesson-code summary").click();
    await editor.fill("// Edited before the file was read\n" + await editor.inputValue());
    await page.evaluate(() => window.releaseWorkspaceFile!());
    await expect(editor).toHaveValue(/^\/\/ Edited before the file was read/);
    await expect(status).toHaveText("Model edited.");
    await expect(page.locator("#workspace-download")).toBeHidden();
  } finally {
    await page.close();
  }
}

export async function discoverWorkspaceChecks(context: BrowserContext, url: string, expect: typeof playwright.expect) {
  const page = await context.newPage();
  const model = `
model Notifications {
  const permitted: Bool
  var visible: Bool
  init { not visible }
  action publish() when permitted and not visible { visible := true }
  invariant Hidden = not visible
  predicate Published = visible
  scenario Enabled { bind permitted = true }
  scenario Disabled { bind permitted = false }
  check Hidden in Disabled
  check Hidden in Enabled
  find reachable Published in Enabled
}
`;
  try {
    await page.goto(url);
    await page.locator("#lesson-workspace > summary").click();
    await page.locator("#workspace-model").setInputFiles({
      name: "notifications.model", mimeType: "text/plain", buffer: Buffer.from(model),
    });
    const status = page.locator("#workspace-declaration-status");
    const scenario = page.locator("#workspace-scenario");
    const property = page.locator("#workspace-property");
    const result = page.locator("#workspace-result");
    await expect(status).toContainText("Loaded declared checks.");
    await expect(scenario).toHaveValue("Disabled");
    await expect(property).toHaveValue("Hidden");
    assert.deepEqual(await page.locator("#workspace-properties option").allTextContents(), ["Hidden"]);
    await page.locator("#workspace-run").click();
    await expect(result).toContainText("Disabled · Hidden · holds");
    await scenario.fill("Enabled");
    assert.deepEqual(await page.locator("#workspace-properties option").allTextContents(),
      ["Hidden", "Published"]);
    await page.locator("#workspace-run").click();
    await expect(result).toContainText("Enabled · Hidden · violation");
    await page.locator("#workspace-operation").selectOption("contrast");
    assert.deepEqual(await page.locator("#workspace-alternatives option").allTextContents(), ["Disabled"]);
    await expect(page.locator("#workspace-alternative")).toHaveValue("Disabled");
    await expect(page.locator("#workspace-command")).toHaveValue(/--alternative Disabled/);
    await page.locator("#workspace-run").click();
    await expect(result).toContainText("Saved execution · blocked");
    await expect(result).toContainText("Independent Disabled check · holds");
    await page.locator("#lesson-code summary").click();
    await page.locator("#lesson-source").fill(model.replace("scenario Disabled", "scenario Waiting")
      .replace("Hidden in Disabled", "Hidden in Waiting"));
    await expect(page.locator("#workspace-scenarios option")).toHaveCount(0);
    await page.locator("#workspace-read-declarations").click();
    await expect(status).toContainText("Loaded declared checks.");
    assert.deepEqual(await page.locator("#workspace-scenarios option").allTextContents(),
      ["Waiting", "Enabled"]);
    await expect(page.locator("#workspace-download")).toBeHidden();
  } finally {
    await page.close();
  }
}

// Follow the learner's link and compare the lesson's labels with real results.
export async function runRollbackDeclarations(page: Page, expect: typeof playwright.expect) {
  const instructions = page.locator("#run-a-check-from-the-source");
  const policies = [
    ["reorderable", "violation", "Violation found"],
    ["fifo", "holds", "Holds in this finite scope"],
  ] as const;
  for (const [, , label] of policies) {
    await expect(instructions.getByText(label, {exact: true})).toBeVisible();
  }
  await instructions.getByRole("link", {name: "Open in the workbench"}).click();
  await expect(page.locator("#run")).toBeEnabled();
  await page.locator("#compare-heading").click();
  const hint = page.locator("#compare-variables p").filter({hasText: "Optional. Choose up to 16 variables"});
  await expect(hint).toBeVisible();
  await page.locator("#compare-heading").click();
  for (const [scenario, outcome, label] of policies) {
    const line = "ConvergedWhenQuiescent in " + scenario;
    const editor = page.locator(".cm-content");
    await editor.focus();
    await page.keyboard.press("Control+End");
    const declaration = editor.locator(".cm-line").filter({hasText: "check " + line});
    // A phone may wrap the scenario onto the next visual line.
    const position = await declaration.evaluate((row, name) => {
      const text = document.createTreeWalker(row, NodeFilter.SHOW_TEXT);
      for (let node = text.nextNode(); node; node = text.nextNode()) {
        const start = node.textContent?.indexOf(name) ?? -1;
        if (start < 0) continue;
        const token = document.createRange();
        token.setStart(node, start);
        token.setEnd(node, start + name.length);
        const rect = token.getClientRects()[0];
        if (!rect) throw Error("Missing rendered scenario range");
        const line = row.getBoundingClientRect();
        return {x: rect.left - line.left + rect.width / 2, y: rect.top - line.top + rect.height / 2};
      }
      throw new Error("Missing scenario in declaration: " + name);
    }, scenario);
    await declaration.click({position});
    const action = page.locator("#source-actions button");
    await expect(action).toHaveText("Run " + line);
    if (scenario === "reorderable") await page.keyboard.press("Alt+Enter");
    else await action.click();
    await expect(page.locator("#scenario")).toHaveValue(scenario);
    await expect(page.locator("#property")).toHaveValue("ConvergedWhenQuiescent");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", outcome);
    await expect(page.locator("#verdict")).toHaveText(label);
    if (scenario === "reorderable") {
      await page.getByRole("button", {name: "View witness", exact: true}).click();
      const witness = page.locator(".witness");
      for (let i = 1; i <= 4; i++) {
        await witness.getByRole("button", {name: "Next", exact: true}).click();
        await expect(page.locator("#step-index")).toHaveValue(String(i));
      }
      const full = witness.locator("details").filter({hasText: "Full state"}).first();
      await full.locator("summary").first().click();
      await expect(full.locator("dl")).toBeVisible();
      await expect(full).toHaveText(/intent.*V1.*running.*V2/s);
      await page.getByRole("link", {name: "Source", exact: true}).click();
    }
  }
}

import assert from "node:assert/strict";
import { createHash } from "node:crypto";

export async function exploreRollbackWorkspace(page, expect) {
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
  const original = JSON.parse(await evidence.textContent()).report;
  await expect(command).not.toHaveValue(/--trace/);
  await page.locator("#workspace-property").fill("Quiescent");
  await run.click();
  await expect(result).toContainText("found");
  await expect(result).toContainText("Kept the saved trace.");
  await operation.selectOption("replay");
  await expect(command).toHaveValue("model-workbench replay rollback.model rollback.trace.json --work-limit " + ordinaryWork);
  await run.click();
  await expect(result).toContainText("Replay verified");
  assert.deepEqual(JSON.parse(await evidence.textContent()).report.witness, original.witness);
  await operation.selectOption("contrast");
  await expect(command).toHaveValue(/--baseline reorderable --alternative fifo --property ConvergedWhenQuiescent/);
  await run.click();
  await expect(result).toContainText("Saved execution · blocked");
  await expect(result).toContainText("Independent fifo check · holds");
  assert.equal(JSON.parse(await evidence.textContent()).report.baseline.replay.trace, original.trace);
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
  const edited = JSON.parse(await evidence.textContent()).report;
  assert.equal(JSON.parse(edited.trace).payload.source_sha256,
    createHash("sha256").update(await editor.inputValue()).digest("hex"));
  await page.locator("#lesson-reset").click();
  await expect(operation).toHaveValue("check");
}

export async function rejectStaleWorkspaceTrace(context, url, expect) {
  const page = await context.newPage();
  try {
    await page.addInitScript(() => {
      const NativeWorker = window.Worker;
      window.Worker = class extends NativeWorker {
        postMessage(data) {
          const envelope = JSON.parse(data);
          const request = JSON.parse(envelope.request);
          // Deliberately deliver the wrong trace with the current message identity.
          const report = {
            kind: "check", outcome: "violation",
            trace: JSON.stringify({payload: {
              source_sha256: "a".repeat(64), scenario: request.scenario, property: request.property,
            }}),
            selection: {scenario: request.scenario, property: request.property},
            witness: {steps: []},
          };
          const response = JSON.stringify({ok: true, report});
          const message = {type: "result", id: envelope.id, revision: envelope.revision, response};
          window.sendStaleWorkspaceTrace = () => this.dispatchEvent(
            new MessageEvent("message", {data: JSON.stringify(message)})
          );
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
    await page.evaluate(() => window.sendStaleWorkspaceTrace());
    await expect(result).toContainText("Could not interpret");
    await expect(page.locator("#workspace-download")).toBeHidden();
    await page.locator("#workspace-run").click();
    await expect(result).toHaveText("Checking…");
    await page.locator("#workspace-cancel").click();
    await page.evaluate(() => window.sendStaleWorkspaceTrace());
    await expect(result).toContainText("Cancelled");
    await expect(page.locator("#workspace-evidence")).toBeEmpty();
    await page.evaluate(() => {
      const digest = crypto.subtle.digest.bind(crypto.subtle);
      crypto.subtle.digest = async (...args) => {
        await new Promise(resolve => { window.releaseWorkspaceDigest = resolve; });
        return digest(...args);
      };
    });
    await page.locator("#workspace-run").click();
    await page.evaluate(() => window.sendStaleWorkspaceTrace());
    await expect(page.locator("#workspace-evidence")).not.toBeEmpty();
    await page.locator("#workspace-cancel").click();
    await page.evaluate(() => window.releaseWorkspaceDigest());
    await expect(result).toContainText("Cancelled");
    await expect(page.locator("#workspace-evidence")).toBeEmpty();
  } finally {
    await page.close();
  }
}

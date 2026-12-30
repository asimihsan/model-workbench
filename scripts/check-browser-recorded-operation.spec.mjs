import { createRequire } from "node:module";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

const require = createRequire(new URL("../crates/web/bridge/package.json", import.meta.url));
const { test, expect } = require("@playwright/test");

test("inspect the model actions within one recorded SQLite delivery", async ({ page }) => {
  const evidence = process.env.WORKBENCH_BROWSER_OPERATION_FIXTURE;
  test.skip(!evidence, "Supply the operation recordings from mise run conformance:inbox");
  await page.goto("?example=rollback");
  await expect(page.locator("#run")).toBeEnabled();

  const panel = page.getByRole("region", { name: "Implementation recording" });
  const next = panel.getByRole("button", { name: "Next observation" });
  const report = page.locator("#recording-check-file");
  const recording = page.locator("#conformance-recording-file");
  const fixture = (name, file) => join(evidence, name, file);
  async function open(name) {
    await recording.setInputFiles(fixture(name, "recording.json"));
    await report.setInputFiles(fixture(name, "check.json"));
  }

  await page.locator("#source-file").setInputFiles(fixture("complete", "inbox.model"));
  await expect(page.locator("#property")).toHaveValue("AtMostOnce");
  await open("complete");
  await expect(panel).toContainText("Saved check matched 2 commands");
  await next.click();
  await expect(panel).toContainText("Saved model path · submit");
  await expect(panel).not.toContainText("Saved model path · apply");
  await next.click();
  await expect(panel).toContainText("Command 2 · deliver");
  await expect(panel).toContainText("Observed reply · ack");
  await expect(panel.getByRole("heading", { name: /^Saved model path/ })).toHaveText([
    "Saved model path · apply", "Saved model path · recordMarker",
  ]);
  await expect(next).toBeDisabled();

  const stored = JSON.parse(await readFile(fixture("complete", "check.json"), "utf8"));
  stored.result.command_ends = [1, 2, 3];
  await report.setInputFiles({
    name: "bad-boundaries.check.json",
    mimeType: "application/json",
    buffer: Buffer.from(JSON.stringify(stored)),
  });
  await expect(panel).toContainText("The check outcome is inconsistent with the recorded steps.");

  await open("missing-marker");
  await expect(panel).toContainText("Saved check found a mismatch at command 2");
  await expect(panel).toContainText("Observed reply · ack");
  await expect(panel).toContainText("operation mapping");

  await open("interrupted");
  await expect(panel).toContainText("Saved check unresolved at position 2 · capture interrupted");
  await expect(panel).toContainText("Capture ended before the next command");

  await open("budget");
  await expect(panel).toContainText("Saved check unresolved at position 2 · verification limit reached");
  await expect(panel).toContainText("Command 2 · deliver");
});

test("replay an obligation that starts between writes in one recorded command", async ({ page }, info) => {
  const evidence = process.env.WORKBENCH_BROWSER_OPERATION_FIXTURE;
  const cli = process.env.WORKBENCH_BROWSER_RECORDING_CLI;
  test.skip(!evidence || !cli, "Supply the native operation recordings and checker");

  await page.context().route("**/pkg/engine-worker.js", async (route) => {
    const worker = await route.fetch();
    const script = await worker.text();
    const execute = "const response = session.execute(request.request);";
    expect(script).toContain(execute);
    await route.fulfill({ response: worker, body: script.replace(execute, `
      let response = session.execute(request.request);
      const input = JSON.parse(request.request);
      const envelope = JSON.parse(response);
      if (envelope.ok) {
        const report = envelope.report;
        if (input.operation === "recording_response" && input.work_limit === "65025") {
          report.observation_work = input.work_limit;
        } else if (input.operation === "recording_response" && input.work_limit === "18446744073709551615") {
          report.setup_work = "1";
          report.observation_work = "18446744073709551615";
        } else if (input.operation === "recording_continuation" && input.work_limit === "65026") {
          report.continuation_work = input.work_limit;
        } else if (input.operation === "replay" && input.work_limit === "65027") {
          report.work = "65028";
        } else if (input.operation === "replay" && input.work_limit === "65028") {
          delete report.work;
        }
        response = JSON.stringify(envelope);
      }
    `) });
  });

  const complete = join(evidence, "complete");
  const original = await readFile(join(complete, "inbox.model"), "utf8");
  const source = original.replace("  scenario Split", [
    "  temporal MarkerAfterEffect = all r in Request:",
    "    always((pending == AwaitingMarker(r)) implies eventually(r in inbox))",
    "  temporal AcknowledgeAfterEffect = all r in Request:",
    "    always((pending == AwaitingMarker(r)) implies eventually(r in acknowledged))",
    "  check MarkerAfterEffect in Split",
    "  check AcknowledgeAfterEffect in Split",
    "  scenario Split",
  ].join("\n"));
  expect(source).not.toBe(original);
  const sourceFile = info.outputPath("response.model");
  const recordingFile = info.outputPath("response.recording.json");
  const recording = JSON.parse(await readFile(join(complete, "recording.json"), "utf8"));
  recording.source_sha256 = createHash("sha256").update(source).digest("hex");
  await writeFile(sourceFile, source);
  await writeFile(recordingFile, JSON.stringify(recording));
  const checked = spawnSync(cli, [
    "check-recording", sourceFile, "--scenario", "Split", "--json",
    "--operation-mapping", join(complete, "mapping.json"), "--recording", recordingFile,
  ], { encoding: "utf8", timeout: 15_000 });
  expect(checked.error).toBeUndefined();
  expect(checked.status, checked.stderr).toBe(0);

  await page.goto("?example=rollback");
  await expect(page.locator("#run")).toBeEnabled();
  await page.locator("#source-file").setInputFiles(sourceFile);
  await page.locator("#conformance-recording-file").setInputFiles(recordingFile);
  await page.locator("#recording-check-file").setInputFiles({
    name: "response.check.json", mimeType: "application/json", buffer: Buffer.from(checked.stdout),
  });
  const panel = page.getByRole("region", { name: "Implementation recording" });
  await expect(panel).toContainText("Saved check matched 2 commands");
  const property = panel.getByLabel("Response property");
  const observe = panel.getByRole("button", { name: "Observe response" });
  const result = panel.locator("#recording-response-result");
  const work = page.getByLabel("Work limit", { exact: true });
  const fair = panel.getByRole("button", { name: "Check fair futures for the trigger at state 2" });
  const replay = panel.getByRole("button", { name: "Replay modeled failure" });
  const save = panel.getByRole("button", { name: "Save modeled failure trace" });
  const fairResult = panel.locator("#recording-fair-result");
  await page.getByText("Advanced search options", { exact: true }).click();
  await property.selectOption("MarkerAfterEffect");
  const request = recording.steps[1].arguments.find(({ name }) => name === "request").value;
  await panel.getByLabel("Quantified bindings (JSON)").fill(JSON.stringify([{ name: "r", value: request }]));

  // Fixture-specific work boundaries separate a truncated observation from a completed one.
  await work.fill("924");
  await observe.click();
  await expect(result).toContainText("Work limit reached after observing 3 states.");
  await expect(result).toContainText("Triggered at state 2. Pending at the last observed state.");
  await expect(fair).toHaveCount(0);
  await expect(panel).toContainText("Saved check matched 2 commands");

  await work.fill("925");
  await expect(result).toHaveCount(0);
  await observe.click();
  await expect(result).toContainText("Observed 4 states on the replayed path.");
  await expect(result).toContainText("Triggered at state 2. Discharged at state 3.");
  await expect(fair).toHaveCount(0);

  await property.selectOption("AcknowledgeAfterEffect");
  await work.fill("65023");
  await observe.click();
  await expect(result).toContainText("Observed 4 states on the replayed path.");
  await expect(result).toContainText("Triggered at state 2. Pending at the last observed state.");
  await fair.click();
  await expect(fairResult).toContainText("The fair continuation check reached its work limit.");
  await expect(replay).toHaveCount(0);
  await expect(save).toHaveCount(0);
  await expect(panel).toContainText("Saved check matched 2 commands");

  await work.fill("65024");
  await expect(result).toHaveCount(0);
  await expect(fair).toHaveCount(0);
  await expect(fairResult).toHaveCount(0);
  await observe.click();
  await expect(result).toContainText("Triggered at state 2. Pending at the last observed state.");
  await fair.click();
  await expect(fairResult).toContainText("can leave this obligation pending forever");
  await expect(save).toBeEnabled();
  await replay.click();
  const replayResult = panel.locator("#recording-fair-replay-result");
  await expect(replayResult).toContainText("Modeled failure replay verified");
  await expect(panel).toContainText("Saved check matched 2 commands");

  for (const limit of ["65025", "18446744073709551615"]) {
    await work.fill(limit);
    await observe.click();
    await expect(result).toContainText("reported work outside the requested limit");
    await expect(fair).toHaveCount(0);
  }

  await work.fill("65026");
  await observe.click();
  await expect(result).toContainText("Observed 4 states");
  await fair.click();
  await expect(fairResult).toContainText("reported work outside the requested limit");
  await expect(replay).toHaveCount(0);
  await expect(save).toHaveCount(0);

  for (const [limit, message] of [
    ["65027", "reported work outside the requested limit"],
    ["65028", "invalid model path evidence"],
  ]) {
    await work.fill(limit);
    await observe.click();
    await expect(result).toContainText("Observed 4 states");
    await fair.click();
    await expect(fairResult).toContainText("can leave this obligation pending forever");
    await replay.click();
    await expect(replayResult).toContainText(message);
    await expect(panel).toContainText("Saved check matched 2 commands");
  }
});

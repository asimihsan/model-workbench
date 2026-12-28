import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const require = createRequire(new URL("../crates/web/bridge/package.json", import.meta.url));
const { test, expect } = require("@playwright/test");

// Hold the Rust edit debounce without affecting UI rendering, fetches, or Worker timers.
function holdEditDebounce(initiallyHeld) {
  const schedule = window.setTimeout.bind(window);
  const cancel = window.clearTimeout.bind(window);
  const held = new Map();
  const descriptions = [];
  const operations = [];
  let holding = initiallyHeld;
  window.setTimeout = (callback, delay, ...args) => {
    if (!holding || delay !== 500 || !new Error().stack?.includes("wasm")) {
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
      if (request.operation === "describe") descriptions.push(request.source);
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
}

test("catalog and exact local source populate choices without waiting for typing", async ({ page }) => {
  await page.addInitScript(holdEditDebounce, true);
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
  expect(await page.evaluate(() => window.choiceRefresh.operations())).toEqual(["describe", "describe"]);
  expect(await page.evaluate(() => window.choiceRefresh.held())).toBe(0);
});

test("typing requests one description for the final source after the debounce", async ({ page }) => {
  await page.addInitScript(holdEditDebounce, false);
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
  expect(descriptions[1].trimEnd()).toBe(`${initial.trimEnd()}\n// first edit\n// second edit`);
});

test("quality report selects its exact source range and becomes stale after edits", async ({ page }) => {
  await page.addInitScript(holdEditDebounce, true);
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
  const report = {
    schema: "model-workbench/quality/v3",
    source_sha256: createHash("sha256").update(source).digest("hex"),
    engine: { version: "0.1.0", revision: null },
    status: "cutoff", work: "2", work_limit: "2", work_is_lower_bound: false,
    probes: [{
      id: "antecedent", kind: "branch", scenario: "S", property: "Safe",
      status: "cutoff",
      diagnostic: { kind: "cutoff", message: "Work limit reached", span: null },
      expect: { kind: "holds_with_visited_arms", arms: [1] }, judgement: "unresolved", reason: "cutoff",
      evidence: {
        work: "2", work_is_lower_bound: false,
        selection: { model: "Branches", scenario: "S", property: "Safe", scope: {}, bindings: [] },
        result: { verdict: "cutoff", states: "1" },
        branches: { start, end: start + Buffer.byteLength(condition), arm_count: 2, entered_arms: [1], exhaustive: false },
      },
    }],
  };
  const upload = async (data) => page.locator("#coverage-report-file").setInputFiles({
    name: "quality.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(data)),
  });
  await upload(report);
  const coverage = page.getByRole("region", { name: "Branch coverage" });
  await expect(coverage).toContainText("Work limit reached");
  await expect(coverage).toContainText("Arms unobserved in this check 0.");
  await expect(coverage).not.toContainText("Reported unreachable arms");
  await upload({ ...report, source_sha256: "0".repeat(64) });
  await expect(page.locator("#coverage-status")).toContainText("different model source");
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "holds");
  await expect(page.locator("#stale-result")).toHaveCount(0);
  await expect(coverage.getByRole("button", { name: "Show condition in source" })).toHaveCount(0);

  report.status = "complete";
  report.probes[0].status = "complete";
  report.probes[0].diagnostic = null;
  report.probes[0].judgement = "unmet";
  report.probes[0].reason = "violation";
  report.probes[0].evidence.result.verdict = "violation";
  await upload(report);
  await expect(coverage).toContainText("Saved verdict · violation");
  await expect(coverage).not.toContainText("Reported unreachable arms");
  report.probes[0].evidence.result.verdict = "holds";
  report.probes[0].evidence.branches.exhaustive = true;
  report.probes[0].judgement = "met";
  report.probes[0].reason = null;
  await upload(report);
  await expect(coverage).toContainText("Reported unreachable arms 0.");
  await expect(page.locator("#run")).toBeEnabled();
  await coverage.getByRole("button", { name: "Show condition in source" }).click();
  const editor = page.locator(".cm-content");
  await expect(editor).toBeFocused();
  await page.keyboard.insertText("false");
  await expect(editor).toContainText("invariant Safe = false");
  await expect(coverage).toContainText("earlier editor source");
  await expect(coverage.getByRole("button", { name: "Show condition in source" })).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => window.choiceRefresh.held())).toBe(1);
  await upload(report);
  await expect(page.locator("#coverage-status")).toContainText("different model source");
  expect(await page.evaluate(() => window.choiceRefresh.held())).toBe(1);
  await page.evaluate(() => window.choiceRefresh.release());
  await expect(page.locator("#run")).toBeEnabled();
});

test("open a native quality report for the blocked Rollback example", async ({ page }) => {
  const fixture = process.env.WORKBENCH_BROWSER_QUALITY_FIXTURE;
  expect(fixture, "Run mise run check:browser to generate the native quality fixture").toBeTruthy();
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

test("inspect a saved mismatch, reject another recording, and show a capture interruption", async ({ page }) => {
  await page.goto("?example=rollback");
  await expect(page.locator("#run")).toBeEnabled();
  const source = "// independently recorded\r\nmodel Imported {\r\n init { true }\r\n invariant Safe = true\r\n scenario S {}\r\n check Safe in S\r\n}\r\n";
  await page.locator("#source-file").setInputFiles({
    name: "recorded.model", mimeType: "text/plain", buffer: Buffer.from(source),
  });
  await expect(page.locator("#property")).toHaveValue("Safe");

  const identify = (completion) => ({
    source_sha256: createHash("sha256").update(source).digest("hex"),
    scenario: "S", property: "Safe", instance: { scope: {}, bindings: [] },
    implementation_revision: "demo1", mapping_revision: "mapping1",
    mapping_sha256: "b".repeat(64), completion,
  });
  const command = { command: "deliver", arguments: [], reply: "applied", destination: [] };
  const serialize = (identity, result) => {
    const recording = JSON.stringify({ schema: "model-workbench/recording/v1", ...identity, initial: [], steps: [command] });
    const check = JSON.stringify({
      schema: "model-workbench/recording-check/v1", ...identity,
      recording_sha256: createHash("sha256").update(recording).digest("hex"),
      work: "7", work_limit: "10", result,
    });
    return { recording, check };
  };
  const upload = (id, value) => page.locator(id).setInputFiles({
    name: "evidence.json", mimeType: "application/json", buffer: Buffer.from(value),
  });
  const mismatch = serialize(identify("complete"), {
    status: "mismatch", step: 1,
    observed: { command: "deliver", arguments: [], reply: "applied", fields: [] },
    expected_examples: [{ action: "deliver", reply: "duplicate", fields: [] }],
  });
  await upload("#conformance-recording-file", mismatch.recording);
  await upload("#recording-check-file", mismatch.check);
  const panel = page.getByRole("region", { name: "Implementation recording" });
  await expect(panel).toContainText("Saved check found a mismatch at command 1");
  await expect(panel).toContainText("Observed reply · applied");
  await expect(panel).toContainText("Expected reply · duplicate");
  await panel.getByRole("button", { name: "Previous observation" }).click();
  await expect(panel).toContainText("Initial observation");
  await expect(panel).not.toContainText("Expected reply · duplicate");

  await upload("#conformance-recording-file", `\uFEFF${mismatch.recording}`);
  await expect(panel).toContainText("Invalid normalized recording");


  const interrupted = serialize(identify("interrupted"), {
    status: "unresolved", step: 2, reason: "interrupted",
  });
  await upload("#conformance-recording-file", interrupted.recording);
  await expect(panel).toContainText("does not match the selected recording");
  await upload("#recording-check-file", interrupted.check);
  await expect(panel).toContainText("Saved check unresolved at position 2");
  await expect(panel).toContainText("Capture ended before the next command");
  await expect(panel.getByRole("button", { name: "Next observation" })).toBeDisabled();
});

test("inspect the independently recorded Durable Inbox delivery", async ({ page }) => {
  const fixture = process.env.WORKBENCH_BROWSER_RECORDING_FIXTURE;
  test.skip(!fixture, "Supply the recording exports from mise run conformance:inbox");

  await page.goto("?example=rollback");
  await expect(page.locator("#run")).toBeEnabled();
  const model = new URL("../examples/durable-inbox/durable_inbox.model", import.meta.url);
  const source = page.locator("#source-file");
  const recording = page.locator("#conformance-recording-file");
  const report = page.locator("#recording-check-file");
  const panel = page.getByRole("region", { name: "Implementation recording" });
  const previous = panel.getByRole("button", { name: "Previous observation" });
  const next = panel.getByRole("button", { name: "Next observation" });
  const loadRecording = (name) => recording.setInputFiles(join(fixture, name + ".recording.json"));
  const loadReport = (name) => report.setInputFiles(join(fixture, name + ".check.json"));
  await source.setInputFiles(fileURLToPath(model));
  await expect(page.locator("#property")).toHaveValue("AtMostOnce");

  const split = "same_split_recording_against_atomic";
  await loadRecording(split);
  await loadReport(split);
  await expect(panel).toContainText("Saved check found a mismatch at command 2");
  await expect(panel).toContainText("Command 2 · deliver");
  await expect(panel).toContainText("Observed reply · effect_committed");
  await expect(panel).toContainText("Expected reply · applied");
  const cli = process.env.WORKBENCH_BROWSER_RECORDING_CLI;
  expect(cli).toBeTruthy();
  for (const [button, steps, status, exit] of [
    ["Save observations before mismatch", 1, "matched", 0],
    ["Save observations through mismatch", 2, "mismatch", 1],
  ]) {
    const downloading = page.waitForEvent("download");
    await panel.getByRole("button", { name: button }).click();
    const download = await downloading;
    const file = await download.path();
    expect(file).toBeTruthy();
    const bytes = await readFile(file);
    expect(JSON.parse(bytes).steps).toHaveLength(steps);
    const checked = spawnSync(cli, [
      "check-recording", fileURLToPath(model), "--scenario", "Safe", "--json",
      "--recording", file, "--mapping", join(fixture, "mapping.json"),
    ], { encoding: "utf8", timeout: 15_000 });
    expect(checked.error).toBeUndefined();
    expect(checked.status, checked.stderr).toBe(exit);
    const rechecked = JSON.parse(checked.stdout);
    expect(rechecked.recording_sha256).toBe(createHash("sha256").update(bytes).digest("hex"));
    expect(rechecked.result.status).toBe(status);
    if (status === "matched") expect(rechecked.result.steps).toBe(steps);
    else expect(rechecked.result.step).toBe(steps);
  }
  await previous.click();
  await expect(panel).toContainText("Command 1 · submit");
  await expect(panel).not.toContainText("Expected reply · applied");

  await page.locator("#scenario").selectOption("Forgotten");
  await page.locator(".advanced summary").click();
  await page.locator("#work-limit").fill("0");
  const useRecorded = panel.getByRole("button", { name: "Use recorded configuration" });
  await useRecorded.click();
  await expect(page.locator("#scenario")).toHaveValue("Safe");
  await expect(page.locator("#property")).toHaveValue("AtMostOnce");
  await expect(page.locator("#pin-status")).toContainText("The next check uses this exact assignment");
  await page.locator("#run").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "cutoff");
  await page.locator("#work-limit").fill("5000000");
  await page.locator("#run").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "holds");
  await expect(page.locator("#selected-solver")).toContainText("Pinned configuration");
  await expect(panel).toContainText("Saved check found a mismatch at command 2");

  await loadRecording("atomic");
  await expect(panel).toContainText("does not match the selected recording");
  await expect(useRecorded).toHaveCount(0);
  await loadReport("atomic");
  await expect(panel).toContainText("Saved check matched 7 commands");
  await expect(panel).toContainText("Initial observation");
  await expect(panel).toContainText("Saved model path · initial state");
  await next.click();
  await expect(panel).toContainText("Command 1 · submit");
  await expect(panel).toContainText("Saved model path · submit");

  await loadRecording("observation_timeout");
  await loadReport("observation_timeout");
  await expect(panel).toContainText("Saved check unresolved at position 2");
  await expect(panel).toContainText("Capture ended before the next command");
  await expect(panel.getByRole("button", { name: "Save observations through mismatch" })).toHaveCount(0);
  await expect(next).toBeDisabled();

  await source.setInputFiles({
    name: "edited-inbox.model",
    mimeType: "text/plain",
    buffer: Buffer.concat([await readFile(model), Buffer.from("\n// new source\n")]),
  });
  await expect(panel).toContainText("different model source");
  await expect(next).toHaveCount(0);
  await expect(useRecorded).toHaveCount(0);
});

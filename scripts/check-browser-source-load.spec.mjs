import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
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

test("editor run shortcut leaves pending policy refresh intact", async ({ page }) => {
  await page.addInitScript(holdEditDebounce, true);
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
  expect(await page.evaluate(() => window.choiceRefresh.operations())).toEqual(["describe"]);
  await page.evaluate(() => window.choiceRefresh.release());
  await expect(settings).toContainText("order = Fifo");
  await expect(choices.locator("[aria-pressed=true]")).toHaveCount(2);
  await page.locator(".cm-content").focus();
  await page.keyboard.press("ControlOrMeta+Enter");
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "holds");
});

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

test("opening a model rejects invalid UTF-8 and preserves a valid file's leading BOM", async ({ page }) => {
  await page.addInitScript(holdEditDebounce, true);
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
  const recheckPrefix = async (original, button, steps, status, exit) => {
    const downloading = page.waitForEvent("download");
    await panel.getByRole("button", { name: button }).click();
    const download = await downloading;
    const file = await download.path();
    expect(file).toBeTruthy();
    const bytes = await readFile(file);
    const saved = JSON.parse(await readFile(join(fixture, original + ".recording.json"), "utf8"));
    expect(JSON.parse(bytes)).toEqual({ ...saved, completion: "complete", steps: saved.steps.slice(0, steps) });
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
  };
  await recheckPrefix(split, "Save observations before mismatch", 1, "matched", 0);
  await recheckPrefix(split, "Save observations through mismatch", 2, "mismatch", 1);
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
  await recheckPrefix("atomic", "Save observations through this position", 1, "matched", 0);
  await previous.click();
  await recheckPrefix("atomic", "Save observations through this position", 0, "matched", 0);
  await expect(panel).toContainText("Saved check matched 7 commands");

  await loadRecording("observation_timeout");
  await loadReport("observation_timeout");
  await expect(panel).toContainText("Saved check unresolved at position 2");
  await expect(panel).toContainText("Capture ended before the next command");
  await expect(panel.getByRole("button", { name: "Save observations through mismatch" })).toHaveCount(0);
  await expect(panel.getByRole("button", { name: "Save observations through this position" })).toHaveCount(0);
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

test("observe pending and discharged responses on a replayed Inbox recording", async ({ page }, info) => {
  const fixture = process.env.WORKBENCH_BROWSER_RECORDING_FIXTURE;
  const cli = process.env.WORKBENCH_BROWSER_RECORDING_CLI;
  test.skip(!fixture || !cli, "Supply the native recording exports and checker");
  const original = await readFile(new URL("../examples/durable-inbox/durable_inbox.model", import.meta.url), "utf8");
  const source = original.replace("  scenario Safe", [
    "  temporal AppliedAfterSubmit = all r in Request:",
    "    always((r in requests and applications[r] == Never) implies eventually(applications[r] != Never))",
    "  check AppliedAfterSubmit in Safe",
    "  scenario Safe",
  ].join("\n"));
  expect(source).not.toBe(original);
  const sourceFile = info.outputPath("response.model");
  await writeFile(sourceFile, source);
  const atomic = JSON.parse(await readFile(join(fixture, "atomic.recording.json"), "utf8"));
  atomic.source_sha256 = createHash("sha256").update(source).digest("hex");
  expect(atomic.steps.slice(0, 2).map((step) => step.command)).toEqual(["submit", "deliver"]);
  const queryBinding = [{ name: "r", value: atomic.steps[0].arguments.find(({ name }) => name === "request").value }];
  const capture = async (through) => {
    const recordingFile = info.outputPath(`through-${through}.recording.json`);
    const bytes = JSON.stringify({ ...atomic, steps: atomic.steps.slice(0, through) });
    await writeFile(recordingFile, bytes);
    const checked = spawnSync(cli, [
      "check-recording", sourceFile, "--scenario", "Safe", "--json",
      "--recording", recordingFile, "--mapping", join(fixture, "mapping.json"),
    ], { encoding: "utf8", timeout: 15_000 });
    expect(checked.error).toBeUndefined();
    expect(checked.status, checked.stderr).toBe(0);
    const report = JSON.parse(checked.stdout);
    expect(report.result.status).toBe("matched");
    expect(report.result.steps).toBe(through);
    await page.locator("#conformance-recording-file").setInputFiles(recordingFile);
    await page.locator("#recording-check-file").setInputFiles({
      name: "evidence.json", mimeType: "application/json", buffer: Buffer.from(checked.stdout),
    });
  };

  await page.addInitScript(() => {
    const post = Worker.prototype.postMessage;
    let hold;
    let send;
    Worker.prototype.postMessage = function (packet, ...args) {
      const envelope = typeof packet === "string" ? JSON.parse(packet) : {};
      if (hold && envelope.request && JSON.parse(envelope.request).operation === hold) {
        hold = undefined;
        send = () => post.call(this, packet, ...args);
        return;
      }
      return post.call(this, packet, ...args);
    };
    window.recordingResponse = {
      hold(operation = "recording_response") { hold = operation; },
      release() { send(); },
    };
  });
  await page.goto("?example=rollback");
  await expect(page.locator("#run")).toBeEnabled();
  await page.locator("#source-file").setInputFiles(sourceFile);
  await page.locator("#scenario").selectOption("Safe");
  await page.locator("#property").selectOption("AtMostOnce");
  await page.locator("#run").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "holds");
  const panel = page.getByRole("region", { name: "Implementation recording" });
  const observe = panel.getByRole("button", { name: "Observe response" });
  const result = panel.locator("#recording-response-result");
  for (const [through, obligation] of [
    [1, "Triggered at state 1. Pending at the last observed state."],
    [2, "Triggered at state 1. Discharged at state 2."],
  ]) {
    await capture(through);
    await expect(panel).toContainText(`Saved check matched ${through} commands`);
    await expect(result).toHaveCount(0);
    await panel.getByLabel("Response property").selectOption("AppliedAfterSubmit");
    await panel.getByLabel("Quantified bindings (JSON)").fill(JSON.stringify(queryBinding));
    await observe.click();
    await expect(result).toContainText(`Observed ${through + 1} states on the replayed path.`);
    await expect(result).toContainText(obligation);
    const fair = panel.getByRole("button", { name: "Check fair futures for the trigger at state 1" });
    if (through === 1) {
      await fair.click();
      await expect(panel.locator("#recording-fair-result")).toContainText("can leave this obligation pending forever");
      await panel.getByRole("button", { name: "Replay modeled failure" }).click();
      await expect(panel.locator("#recording-fair-replay-result")).toContainText("Modeled failure replay verified");
      await expect(panel).toContainText("Saved check matched 1 commands");
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "holds");
      const downloading = page.waitForEvent("download");
      await panel.getByRole("button", { name: "Save modeled failure trace" }).click();
      const tracePath = await (await downloading).path();
      expect(tracePath).toBeTruthy();
      const replay = spawnSync(cli, ["replay", sourceFile, tracePath], { encoding: "utf8", timeout: 15_000 });
      expect(replay.error).toBeUndefined();
      expect(replay.status, replay.stderr).toBe(0);
      expect(replay.stdout).toContain("verdict=valid-replay");
      await expect(panel).toContainText("Saved check matched 1 commands");
      await page.evaluate(() => window.recordingResponse.hold("replay"));
      await panel.getByRole("button", { name: "Replay modeled failure" }).click();
      await expect(page.locator("#cancel")).toBeEnabled();
      await panel.getByLabel("Quantified bindings (JSON)").fill("[]");
      await page.evaluate(() => window.recordingResponse.release());
      await expect(page.locator("#transport-status")).toContainText("selected recording observation changed");
      await expect(panel.locator("#recording-fair-replay-result")).toHaveCount(0);
      await panel.getByLabel("Quantified bindings (JSON)").fill(JSON.stringify(queryBinding));
      await observe.click();
      await expect(result).toContainText(obligation);
      await page.evaluate(() => window.recordingResponse.hold("recording_continuation"));
      await fair.click();
      await expect(page.locator("#cancel")).toBeEnabled();
      await panel.getByLabel("Quantified bindings (JSON)").fill("[]");
      await page.evaluate(() => window.recordingResponse.release());
      await expect(page.locator("#transport-status")).toContainText("selected recording observation changed");
      await expect(panel.locator("#recording-fair-result")).toHaveCount(0);
    } else {
      await expect(fair).toHaveCount(0);
      await expect(panel.locator("#recording-fair-result")).toHaveCount(0);
    }
  }
  await page.evaluate(() => window.recordingResponse.hold());
  await observe.click();
  await expect(page.locator("#cancel")).toBeEnabled();
  await panel.getByLabel("Quantified bindings (JSON)").fill("[]");
  await page.evaluate(() => window.recordingResponse.release());
  await expect(page.locator("#transport-status")).toContainText("selected recording observation changed");
  await expect(result).toHaveCount(0);
  await panel.getByLabel("Quantified bindings (JSON)").fill(JSON.stringify(queryBinding));
  await observe.click();
  await expect(result).toContainText("Discharged at state 2");

  await page.locator(".advanced summary").click();
  await page.locator("#work-limit").fill("0");
  await expect(result).toHaveCount(0);
  await observe.click();
  await expect(result).not.toContainText("Discharged");
  await expect(result).toContainText(/work limit/i);
  await expect(panel).toContainText("Saved check matched 2 commands");
});

test("recording controls leave a pending source refresh intact", async ({page})=>{
  await page.addInitScript(holdEditDebounce,true);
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
  expect(await page.evaluate(()=>window.choiceRefresh.operations().at(-1))).toBe("describe");
});

test("undo stays in the current model after opening another source", async ({ page }) => {
  await page.addInitScript(holdEditDebounce, true);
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

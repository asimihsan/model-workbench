import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {RecordingCheckReply} from "@workbench/recording-check-reply";
import type {RecordingRequest} from "@workbench/recording-request";
import type {ReplayRequest} from "@workbench/replay-request";
import {fixtureList, fixtureObject, readFixtureJson, recordedGrounding} from "./browser-recording-fixtures.mts";

type CheckReport = Extract<RecordingCheckReply, {ok: true}>["report"];
type ObservationReport = Extract<CheckReport, {schema: "model-workbench/recording-check/v1"}>;

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
}

type HeldOperation = Extract<RecordingRequest["operation"], "recording_response" | "recording_continuation">
  | Extract<ReplayRequest["operation"], "replay">;
const responseOperation = "recording_response" satisfies HeldOperation;

declare global {
  interface Window {
    recordingResponse: {
      hold(operation?: HeldOperation): void;
      release(): void;
    };
  }
}

export function registerRecordingSourceCases({test, expect}: Hooks) {
  test("inspect a saved mismatch, reject another recording, and show a capture interruption", async ({ page }) => {
    await page.goto("?example=rollback");
    await expect(page.locator("#run")).toBeEnabled();
    const source = "// independently recorded\r\nmodel Imported {\r\n init { true }\r\n invariant Safe = true\r\n scenario S {}\r\n check Safe in S\r\n}\r\n";
    await page.locator("#source-file").setInputFiles({
      name: "recorded.model", mimeType: "text/plain", buffer: Buffer.from(source),
    });
    await expect(page.locator("#property")).toHaveValue("Safe");

    const identify = (completion: ObservationReport["completion"]) => ({
      source_sha256: createHash("sha256").update(source).digest("hex"),
      scenario: "S", property: "Safe", instance: { scope: {}, bindings: [] },
      implementation_revision: "demo1", mapping_revision: "mapping1",
      mapping_sha256: "b".repeat(64), completion,
    });
    const command = { command: "deliver", arguments: [], reply: "applied", destination: [] };
    const serialize = (identity: ReturnType<typeof identify>, result: ObservationReport["result"]) => {
      const recording = JSON.stringify({ schema: "model-workbench/recording/v1", ...identity, initial: [], steps: [command] });
      const check = JSON.stringify({
        schema: "model-workbench/recording-check/v1", ...identity,
        recording_sha256: createHash("sha256").update(recording).digest("hex"),
        work: "7", work_limit: "10", result,
      } satisfies ObservationReport);
      return { recording, check };
    };
    const upload = (id: string, value: string) => page.locator(id).setInputFiles({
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
    const fixture = process.env["WORKBENCH_BROWSER_RECORDING_FIXTURE"];
    if (!fixture) {
      test.skip(true, "Supply the recording exports from mise run conformance:inbox");
      return;
    }

    await page.goto("?example=rollback");
    await expect(page.locator("#run")).toBeEnabled();
    const model = new URL("../examples/durable-inbox/durable_inbox.model", import.meta.url);
    const source = page.locator("#source-file");
    const recording = page.locator("#conformance-recording-file");
    const report = page.locator("#recording-check-file");
    const panel = page.getByRole("region", { name: "Implementation recording" });
    const previous = panel.getByRole("button", { name: "Previous observation" });
    const next = panel.getByRole("button", { name: "Next observation" });
    const loadRecording = (name: string) => recording.setInputFiles(join(fixture, name + ".recording.json"));
    const loadReport = (name: string) => report.setInputFiles(join(fixture, name + ".check.json"));
    await source.setInputFiles(fileURLToPath(model));
    await expect(page.locator("#property")).toHaveValue("AtMostOnce");

    const split = "same_split_recording_against_atomic";
    await loadRecording(split);
    await loadReport(split);
    await expect(panel).toContainText("Saved check found a mismatch at command 2");
    await expect(panel).toContainText("Command 2 · deliver");
    await expect(panel).toContainText("Observed reply · effect_committed");
    await expect(panel).toContainText("Expected reply · applied");
    const cli = process.env["WORKBENCH_BROWSER_RECORDING_CLI"];
    assert(cli, "Supply the native recording checker");
    const recheckPrefix = async (original: string, button: string, steps: number, status: "matched" | "mismatch", exit: number) => {
      const downloading = page.waitForEvent("download");
      await panel.getByRole("button", { name: button }).click();
      const download = await downloading;
      const file = await download.path();
      expect(file).toBeTruthy();
      const bytes = await readFile(file);
      const saved = fixtureObject(await readFixtureJson(join(fixture, original + ".recording.json")));
      expect(JSON.parse(bytes.toString("utf8"))).toEqual({ ...saved, completion: "complete", steps: fixtureList(saved["steps"]).slice(0, steps) });
      const checked = spawnSync(cli, [
        "check-recording", fileURLToPath(model), "--scenario", "Safe", "--json",
        "--recording", file, "--mapping", join(fixture, "mapping.json"),
      ], { encoding: "utf8", timeout: 15_000 });
      expect(checked.error).toBeUndefined();
      expect(checked.status, checked.stderr).toBe(exit);
      const rechecked = fixtureObject(JSON.parse(checked.stdout));
      const outcome = fixtureObject(rechecked["result"]);
      expect(rechecked["recording_sha256"]).toBe(createHash("sha256").update(bytes).digest("hex"));
      expect(outcome["status"]).toBe(status);
      if (status === "matched") expect(outcome["steps"]).toBe(steps);
      else expect(outcome["step"]).toBe(steps);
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
    const fixture = process.env["WORKBENCH_BROWSER_RECORDING_FIXTURE"];
    const cli = process.env["WORKBENCH_BROWSER_RECORDING_CLI"];
    if (!fixture || !cli) {
      test.skip(true, "Supply the native recording exports and checker");
      return;
    }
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
    const atomic = fixtureObject(await readFixtureJson(join(fixture, "atomic.recording.json")));
    atomic["source_sha256"] = createHash("sha256").update(source).digest("hex");
    const recordedSteps = fixtureList(atomic["steps"]);
    expect(recordedSteps.slice(0, 2).map(step => fixtureObject(step)["command"])).toEqual(["submit", "deliver"]);
    const queryBinding = recordedGrounding(recordedSteps[0]);
    const capture = async (through: number) => {
      const recordingFile = info.outputPath(`through-${through}.recording.json`);
      const bytes = JSON.stringify({ ...atomic, steps: recordedSteps.slice(0, through) });
      await writeFile(recordingFile, bytes);
      const checked = spawnSync(cli, [
        "check-recording", sourceFile, "--scenario", "Safe", "--json",
        "--recording", recordingFile, "--mapping", join(fixture, "mapping.json"),
      ], { encoding: "utf8", timeout: 15_000 });
      expect(checked.error).toBeUndefined();
      expect(checked.status, checked.stderr).toBe(0);
      const report = fixtureObject(JSON.parse(checked.stdout));
      const outcome = fixtureObject(report["result"]);
      expect(outcome["status"]).toBe("matched");
      expect(outcome["steps"]).toBe(through);
      await page.locator("#conformance-recording-file").setInputFiles(recordingFile);
      await page.locator("#recording-check-file").setInputFiles({
        name: "evidence.json", mimeType: "application/json", buffer: Buffer.from(checked.stdout),
      });
    };

    await page.addInitScript(`(() => {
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
      hold(operation = "${responseOperation}") { hold = operation; },
      release() { send(); },
    };
  })();`);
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
    ] as const) {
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
}

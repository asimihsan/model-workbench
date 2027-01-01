import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {RecordingRequest} from "@workbench/recording-request";
import type {ReplayRequest} from "@workbench/replay-request";

const require = createRequire(new URL("../crates/web/bridge/package.json", import.meta.url));
const { test, expect }: typeof playwright = require("@playwright/test");

type ResponseRequest = Extract<RecordingRequest, {operation: "recording_response"}>;
type GroundingBinding = NonNullable<ResponseRequest["grounding"]>[number];
type RequestAtom = Extract<GroundingBinding["value"], {kind: "atom"}>;

const checkRecording = "check_recording" satisfies RecordingRequest["operation"];
const recordingResponse = "recording_response" satisfies RecordingRequest["operation"];
const recordingContinuation = "recording_continuation" satisfies RecordingRequest["operation"];
const replayOperation = "replay" satisfies ReplayRequest["operation"];

declare global {
  interface Window {
    delayRecording?: boolean;
    releaseRecording: () => void;
  }
}

function object(value: unknown): Record<string, unknown> {
  assert(value && typeof value === "object" && !Array.isArray(value), "Expected a fixture object");
  return value as Record<string, unknown>;
}

function list(value: unknown): unknown[] {
  assert(Array.isArray(value), "Expected a fixture list");
  return value;
}

function assertRequestAtom(value: unknown): asserts value is RequestAtom {
  const request = object(value);
  const atom = object(request["value"]);
  assert(request["kind"] === "atom" && typeof atom["sort"] === "string" && typeof atom["name"] === "string",
    "Expected the recorded delivery request atom");
}

async function readJson(path: string | URL): Promise<unknown> {
  return JSON.parse(await readFile(path, "utf8"));
}

test("inspect the model actions within one recorded SQLite delivery", async ({ page }) => {
  const evidence = process.env["WORKBENCH_BROWSER_OPERATION_FIXTURE"];
  if (!evidence) {
    test.skip(true, "Supply the operation recordings from mise run conformance:inbox");
    return;
  }
  await page.goto("?example=rollback");
  await expect(page.locator("#run")).toBeEnabled();

  const panel = page.getByRole("region", { name: "Implementation recording" });
  const next = panel.getByRole("button", { name: "Next observation" });
  const report = page.locator("#recording-check-file");
  const recording = page.locator("#conformance-recording-file");
  const fixture = (name: string, file: string) => join(evidence, name, file);
  async function open(name: string) {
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

  const stored = object(await readJson(fixture("complete", "check.json")));
  object(stored["result"])["command_ends"] = [1, 2, 3];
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
  const evidence = process.env["WORKBENCH_BROWSER_OPERATION_FIXTURE"];
  const cli = process.env["WORKBENCH_BROWSER_RECORDING_CLI"];
  if (!evidence || !cli) {
    test.skip(true, "Supply the native operation recordings and checker");
    return;
  }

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
        if (input.operation === "${recordingResponse}" && input.work_limit === "65025") {
          report.observation_work = input.work_limit;
        } else if (input.operation === "${recordingResponse}" && input.work_limit === "18446744073709551615") {
          report.setup_work = "1";
          report.observation_work = "18446744073709551615";
        } else if (input.operation === "${recordingContinuation}" && input.work_limit === "65026") {
          report.continuation_work = input.work_limit;
        } else if (input.operation === "${replayOperation}" && input.work_limit === "65027") {
          report.work = "65028";
        } else if (input.operation === "${replayOperation}" && input.work_limit === "65028") {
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
  const recording = object(await readJson(join(complete, "recording.json")));
  recording["source_sha256"] = createHash("sha256").update(source).digest("hex");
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
  const delivery = object(list(recording["steps"])[1]);
  const request = list(delivery["arguments"]).map(object).find(argument => argument["name"] === "request");
  const requestValue = request?.["value"];
  assertRequestAtom(requestValue);
  const grounding = [{name: "r", value: requestValue}] satisfies ResponseRequest["grounding"];
  await panel.getByLabel("Quantified bindings (JSON)").fill(JSON.stringify(grounding));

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
    ["65028", "invalid replay evidence"],
  ] as const) {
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

test("check raw SQLite observations without uploading a model or a report", async ({page},testInfo)=>{
  await page.setViewportSize({width:390,height:844});
  await page.goto("?example=durable-inbox");
  const panel = page.getByRole("region",{name:"Implementation recording"});
  const button = (name: string)=>panel.getByRole("button",{name,exact:true});
  await expect(button("Check A · Safe")).toBeEnabled();
  await button("Check A · Safe").focus();
  await expect(button("Check A · Safe")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(panel).toContainText("Browser check found a mismatch at command 2");
  await expect(panel).toContainText("Reproduced saved report A");
  await expect(panel).toContainText("Observed reply · effect_committed");
  await expect(panel).toContainText("Expected reply · applied");
  const pending = page.waitForEvent("download");
  await button("Save recording check").click();
  const saved = testInfo.outputPath("checked.json");
  await (await pending).saveAs(saved);
  const historical = await readJson(new URL("../site/docs/inbox-sample/a.check.json",import.meta.url));
  expect(await readJson(saved)).toEqual(historical);
  await button("Check B · Safe").click();
  await expect(panel).toContainText("Browser check matched 7 commands");
  await expect(panel).toContainText("Reproduced saved report B");
  await button("Check C · Split").click();
  await expect(panel).toContainText("Browser check matched 5 commands");
  await expect(panel).toContainText("Reproduced saved report C");
  await expect(panel).toContainText("AtMostOnce in Split");
  await expect(button("Check recording using selected scenario · Safe")).toBeDisabled();
  await expect(panel).toContainText("For a manual check of this recording, select Split.");
  await expect(button("Save recording check")).toBeEnabled();
  await button("Use recorded configuration").click();
  await expect(button("Check recording using selected scenario · Split")).toBeEnabled();
  await expect(panel).not.toContainText("For a manual check");
  await button("Check interrupted capture").click();
  await expect(panel).toContainText("Browser check unresolved at position 2 · capture interrupted");
  await expect(panel).not.toContainText("Reproduced saved report");
  await page.locator(".advanced summary").click();
  await page.locator("#work-limit").fill("1");
  await button("Check B · Safe").click();
  await expect(panel).toContainText("verification limit reached");
  await expect(panel).not.toContainText("Browser check matched");
  await expect(panel).toContainText("Different work limit");
  await expect(panel).not.toContainText("Reproduced saved report");
  expect(await panel.evaluate(el=>el.scrollWidth<=el.clientWidth)).toBe(true);
});

test("raw operation comparison binds the mapping and rejects late results", async ({page})=>{
  await page.addInitScript(`(()=>{
    const post=Worker.prototype.postMessage;
    Worker.prototype.postMessage=function(packet,...args){
      const envelope=typeof packet==="string"?JSON.parse(packet):{};
      if(window.delayRecording && envelope.request && JSON.parse(envelope.request).operation==="${checkRecording}"){
        window.releaseRecording=()=>post.call(this,packet,...args);
        return;
      }
      return post.call(this,packet,...args);
    };
  })();`);
  await page.goto("?example=durable-inbox");
  await page.locator("#scenario").selectOption("Split");
  const panel=page.getByRole("region",{name:"Implementation recording"});
  const file=async (name: string)=>({name,mimeType:"application/json",buffer:await readFile(
    new URL("../examples/durable-inbox/recordings/"+name,import.meta.url))});
  const mapping=page.locator("#recording-mapping-file");
  await page.locator("#conformance-recording-file").setInputFiles(await file("operation.recording.json"));
  await mapping.setInputFiles(await file("operation.mapping.json"));
  await page.locator("#recording-mapping-kind").selectOption("operation");
  const check=page.locator("#check-recording");
  await check.click();
  await expect(panel).toContainText("Browser check matched 2 commands");
  await panel.getByRole("button",{name:"Next observation"}).click();
  await panel.getByRole("button",{name:"Next observation"}).click();
  await expect(panel).toContainText("recordMarker");
  await page.evaluate(()=>{window.delayRecording=true;});
  await check.click();
  await expect(page.locator("#cancel")).toBeEnabled();
  await mapping.setInputFiles(await file("mapping.json"));
  await page.evaluate(()=>window.releaseRecording());
  await expect(page.locator("#transport-status")).toContainText("selected recording observation changed");
  await expect(panel).not.toContainText("Browser check matched");
  await expect(panel.getByRole("button",{name:"Save recording check"})).toHaveCount(0);
  await page.evaluate(()=>{window.delayRecording=false;});
  await mapping.setInputFiles(await file("operation.mapping.json"));
  await page.locator("#scenario").selectOption("Safe");
  await expect(check).toBeDisabled();
  await expect(panel).toContainText("For a manual check of this recording, select Split.");
  await page.locator("#scenario").selectOption("Split");
  await expect(check).toBeEnabled();
  // A malformed mapping still exercises the Worker diagnostic and its
  // retirement when the selected recording changes.
  await mapping.setInputFiles({name:"invalid.json",mimeType:"application/json",buffer:Buffer.from("{}")});
  await check.click();
  await expect(page.locator("#transport-status")).toContainText("could not complete");
  const diagnostic=panel.getByRole("status");
  await expect(diagnostic).toBeVisible();
  await page.locator("#conformance-recording-file").setInputFiles(await file("atomic.recording.json"));
  await expect(diagnostic).toHaveCount(0);
});

test("a changed work charge cannot reproduce a saved Inbox report", async ({page})=>{
  await page.route("**/pkg/engine-worker.js", async route=>{
    const worker=await route.fetch();
    const script=await worker.text();
    const call="const response = session.execute(request.request);";
    expect(script).toContain(call);
    // Keep transport internally consistent to isolate the independent saved report check.
    const altered = script.replace("const digest = session.presentation_sha256();", `
      const digest = Array.from(new Uint8Array(await crypto.subtle.digest(
        "SHA-256",new TextEncoder().encode(response))),b=>b.toString(16).padStart(2,"0")).join("");
    `);
    expect(altered).not.toEqual(script);
    await route.fulfill({response:worker,body:altered.replace(call,`
      let response = session.execute(request.request);
      const output = JSON.parse(response);
      if (output.ok && JSON.parse(request.request).operation === "${checkRecording}") {
        output.report.work = String(Number(output.report.work) + 1);
        response = JSON.stringify(output);
      }
    `)});
  });
  await page.goto("?example=durable-inbox");
  const panel=page.getByRole("region",{name:"Implementation recording"});
  await panel.getByRole("button",{name:"Check B · Safe"}).click();
  await expect(panel).toContainText("differs from saved report B");
  await expect(panel).not.toContainText("Browser check matched");
  await expect(panel.getByRole("button",{name:"Save recording check"})).toHaveCount(0);
});

test("a one-unit recording check rejects a substituted complete result",async ({page})=>{
  await page.route("**/pkg/engine-worker.js",async route=>{
    const worker=await route.fetch();
    const call="const response = session.execute(request.request);";
    const body=(await worker.text()).replace(call,`
      const input=JSON.parse(request.request);
      let response=session.execute(request.request);
      if(input.operation==="${checkRecording}" && input.work_limit==="1"){
        const full=JSON.parse(session.execute(JSON.stringify({...input,work_limit:"5000000"})));
        full.report.work_limit=full.report.work="1";
        response=JSON.stringify(full);
      }
    `);
    expect(body).toContain("full.report.work_limit");
    await route.fulfill({response:worker,body});
  });
  await page.goto("?example=durable-inbox");
  const panel=page.getByRole("region",{name:"Implementation recording"});
  await page.locator(".advanced summary").click();
  const limit=page.locator("#work-limit");
  await limit.fill("5000001");
  const run=panel.getByRole("button",{name:"Check B · Safe"});
  await run.click();
  await expect(panel).toContainText("Browser check matched 7 commands");
  await expect(panel).toContainText("Different work limit");
  await limit.fill("1");
  await run.click();
  await expect(panel).toContainText("recording response changed in transit");
  await expect(panel).not.toContainText("Browser check matched");
  await expect(panel.getByRole("button",{name:"Save recording check"})).toHaveCount(0);
});

test("Inbox lesson places recording and design controls on screen", async ({page}) => {
  await page.setViewportSize({width:390,height:844});
  await page.goto("?example=durable-inbox#recording-heading");
  const first = page.getByRole("button", {name:"Check A · Safe"});
  await expect(first).toBeEnabled();
  // No click, focus or locator scrolling before checking the landing position.
  await expect(first).toBeInViewport({ratio:1, timeout:3000});
  await expect(page.locator("#recording-heading")).toBeFocused();
  await page.getByRole("button",{name:"Check C · Split"}).click();
  await expect(page.locator("#recording-scenario-hint")).toContainText("manual");
  await page.getByRole("button",{name:"Use recorded configuration"}).click();
  await expect(page.locator("#scenario")).toHaveValue("Split");
  await expect(page.locator("#run")).toBeFocused();
  await expect(page.locator("#run")).toBeInViewport({ratio:1});
});

test("Inbox lesson leaves a reader's chosen focus alone during loading", async ({page}) => {
  let release!: () => void;
  const ready = new Promise<void>(resolve => { release = resolve; });
  await page.route("**/durable_inbox.model", async route => {
    await ready;
    await route.continue();
  });
  const loading = page.waitForRequest("**/durable_inbox.model");
  await page.goto("?example=durable-inbox#recording-heading");
  await loading;
  const link = page.getByRole("link",{name:"Documentation",exact:true});
  await link.focus();
  release();
  await expect(page.getByRole("button",{name:"Check A · Safe"})).toBeEnabled();
  await expect(link).toBeFocused();
});

test("Inbox lesson respects navigation immediately after configuring a check", async ({page}) => {
  await page.goto("?example=durable-inbox#recording-heading");
  await page.getByRole("button",{name:"Check C · Split"}).click();
  const link = page.getByRole("link",{name:"Documentation",exact:true});
  await page.getByRole("button",{name:"Use recorded configuration"}).evaluate(async button => {
    (button as HTMLButtonElement).click();
    document.querySelector<HTMLAnchorElement>('a[href="../docs/"]')!.focus();
    await new Promise<number>(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  });
  await expect(page.locator("#scenario")).toHaveValue("Split");
  await expect(link).toBeFocused({timeout:1000});
});

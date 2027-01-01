import {rejectUnboundLesson} from "./site-lesson-receipts.mts";
import { checkReading } from "./site-reading.mts";
import assert from "node:assert/strict";
import fs from "node:fs/promises";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckRequest} from "@workbench/check-request";
import type {RecordingRequest} from "@workbench/recording-request";
import type {RecordingCheckReply} from "@workbench/recording-check-reply";
import {fixtureList, fixtureObject} from "./browser-recording-fixtures.mts";

type Mutation = "scenario" | "recording" | "marker" | "identity" | "alternative" | "array-like" | "matched" | "mismatch";
type RecordingReport = Extract<RecordingCheckReply, {ok: true}>["report"];

interface InboxProbe {
  post: Worker["postMessage"];
  count: number;
  refreshed?: boolean;
}

interface TestWorker extends Worker {
  question?: string;
  substitution?: InboxProbe;
}

declare global {
  interface Window {
    inboxSwap?: InboxProbe;
  }
}

export async function inspectInbox(page: Page, expect: typeof playwright.expect, origin: string, mount: string) {
  await page.goto(origin + mount + "docs/durable-inbox/");
  await page.locator("article").getByRole("link",{name:"Compare three SQLite recordings in your browser"}).click();
  await expect(page).toHaveURL(origin + mount + "docs/recording-tutorial/");
  await checkReading(page, expect, "recording-tutorial");
  const article = page.locator("article");
  const check = article.getByRole("button",{name:"Check all three recordings"});
  const detail = article.locator("#inbox-detail");
  const lab = article.locator("#inbox-lab");
  // Check the first screen before Playwright can scroll a control into view.
  if (page.viewportSize()?.width === 390 && page.viewportSize()?.height === 844) {
    await expect(check).toBeInViewport({ratio:1});
  }
  await check.evaluate(button=>{(button as HTMLButtonElement).click(); document.querySelector<HTMLButtonElement>("#inbox-stop")!.click();});
  await expect(lab.getByRole("status")).toHaveText("Cancelled.");
  await expect(check).toBeFocused();
  await check.press("Enter");
  await expect(detail.locator("li")).toHaveCount(4,{timeout:35000});
  await expect(detail).toBeFocused();
  assert(await lab.evaluate(el=>el.scrollWidth<=el.clientWidth+1));
  for (const finding of ["Safe disagrees at command 2","Safe matches all 7 commands",
      "Applications of First: Once","Split matches all 5 commands","Applications of First: Repeated",
      "Split violates AtMostOnce","Replayed model actions"]) await expect(detail).toContainText(finding);
  const preview = page.getByText("Preview guided results",{exact:true});
  const marker = "Both show one charge for First. The receiver has no inbox marker. Safe requires a marker for First.";
  await expect(detail.locator("li").first()).toContainText(marker);
  await preview.click();
  await expect(page.locator(".page-copy pre")).toContainText(marker);
  await expect(page.locator(".page-copy pre")).toContainText("Safe disagrees at command 2");
  await expect(page.locator(".page-copy pre")).not.toContainText("source_sha256");
  await preview.click();
  await rejectUnboundLesson(page,expect,check,lab,detail);
  // Forgotten has a real violation and replay on the same model. Neither
  // is evidence for the lesson's Split question.
  for (const change of ["scenario","recording","marker","identity","alternative","array-like"] as const) {
    await page.evaluate(installRecordingProbe,change);
    try {
      await check.click();
      await expect(lab.getByRole("status")).not.toContainText("Checking",{timeout:35000});
      if (change==="scenario") assert.equal(await page.evaluate(()=>window.inboxSwap?.refreshed),true);
      assert.equal(await page.evaluate(()=>window.inboxSwap?.count),1);
      await expect(lab.getByRole("status")).toContainText("Unresolved",{timeout:1000});
      await expect(detail).toBeHidden();
      await expect(preview).toBeHidden();
    } finally {
      await page.evaluate(restoreRecordingProbe);
    }
  }
  // A stale recording must invalidate both the explanation and the copy preview.
  const altered = "**/a.recording.json";
  await page.route(altered,route=>route.fulfill({contentType:"application/json",body:"{}"}));
  try {
    await check.click();
    await expect(lab.getByRole("status")).toContainText("Unresolved");
    await expect(detail).toBeHidden();
    await expect(preview).toBeHidden();
    await expect(page.locator(".page-copy pre")).toBeEmpty();
  } finally { await page.unroute(altered); }
  async function download(label: string, source: string, mimeType = "application/json") {
    const pending = page.waitForEvent("download");
    await article.getByRole("link", {name: label, exact: true}).click();
    const file = await pending;
    const buffer = await fs.readFile(await file.path());
    const name = file.suggestedFilename();
    assert.equal(name, source.split("/").at(-1));
    assert.deepEqual(buffer, await fs.readFile(new URL("../" + source, import.meta.url)));
    return {name, buffer, mimeType};
  }
  await download("inbox model", "examples/durable-inbox/durable_inbox.model", "text/plain");
  const sample = "site/docs/inbox-sample/";
  type Download = Awaited<ReturnType<typeof download>>;
  const pairs: {recording: Download; report: Download}[] = [];
  for (const id of ["a", "b", "c"]) {
    const recording = await download("Recording " + id.toUpperCase(), sample + id + ".recording.json");
    const report = await download("Report " + id.toUpperCase(), sample + id + ".check.json");
    pairs.push({recording, report});
  }
  await download("observation mapping", sample + "mapping.json");
  await article.getByRole("link", {name: "open the inbox model", exact: true}).click();
  await expect(page).toHaveURL(origin + mount + "workbench/?example=durable-inbox#recording-heading");
  await expect(page.getByRole("link",{name:"Return to the recording lesson"})).toHaveAttribute(
    "href", "../docs/recording-tutorial/#inspect-the-commands-one-at-a-time");
  await expect(page.locator("#run")).toBeEnabled();
  await expect(page.locator("#example")).toHaveValue("durable-inbox");
  await expect(page.locator("#property")).toHaveValue("AtMostOnce");
  const panel = page.getByRole("region", {name: "Implementation recording"});
  const next = panel.getByRole("button", {name: "Next observation"});
  for (const [name, scenario] of [["A","Safe"], ["B","Safe"], ["C","Split"]]) {
    await panel.getByRole("button", {name: "Check " + name + " · " + scenario}).click();
    await expect(panel).toContainText("Reproduced saved report " + name);
  }
  async function load(index: number, message: string) {
    const pair = pairs[index];
    assert(pair, "Missing downloaded recording and report");
    await page.locator("#conformance-recording-file").setInputFiles(pair.recording);
    if (index) await expect(panel).toContainText("does not match the selected recording");
    await page.locator("#recording-check-file").setInputFiles(pair.report);
    await expect(panel).toContainText(message);
    await expect(panel).not.toContainText("Reproduced saved report");
  }
  await load(0, "Saved check found a mismatch at command 2");
  await expect(panel).toContainText("Observed reply · effect_committed");
  await expect(panel).toContainText("Expected reply · applied");
  await panel.getByRole("button", {name: "Previous observation"}).click();
  await expect(panel).toContainText("Command 1 · submit");
  await next.click();
  const pending = page.waitForEvent("download");
  await panel.getByRole("button", {name: "Save observations through mismatch"}).click();
  const first = pairs[0];
  assert(first, "Missing original recording");
  const original = fixtureObject(JSON.parse(first.recording.buffer.toString()));
  const saved: unknown = JSON.parse(await fs.readFile(await (await pending).path(), "utf8"));
  assert.deepEqual(saved, {...original, steps: fixtureList(original["steps"]).slice(0, 2)});
  for (const [index, steps, count, reply] of [
    [1, 7, "Once", "deduplicated"],
    [2, 5, "Repeated", "effect_committed"],
  ] as const) {
    await load(index, "Saved check matched " + steps + " commands");
    for (let i = 0; i < 5; i++) await next.click();
    await expect(panel).toContainText("Command 5 · deliver");
    await expect(panel).toContainText("Observed reply · " + reply);
    const applications = panel.locator("dt").filter({hasText: /^applications$/}).first();
    await expect(applications.locator("xpath=following-sibling::dd[1]")).toContainText("First: " + count);
  }
  await panel.getByRole("button", {name: "Use recorded configuration"}).click();
  await expect(page.locator("#scenario")).toHaveValue("Split");
  await expect(page.locator("#property")).toHaveValue("AtMostOnce");
  await expect(page.locator("#pin-status")).toContainText("The next check uses this exact assignment");
  await page.locator("#run").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "violation");
  const result = page.getByRole("link", {name:"View result",exact:true});
  await expect(result).toBeInViewport({ratio:1});
  await result.click();
  await expect(page.locator("#verdict")).toBeInViewport();
  await page.getByRole("button",{name:"View witness",exact:true}).click();
  await page.getByRole("button",{name:"Verify by replay",exact:true}).click();
  await expect(page.locator(".replay-diagram [role=status]")).toContainText("Replay verified · 5 steps");
  await page.locator("#replay").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
}

export async function compareRustWorkers(page: Page, expect: typeof playwright.expect, origin: string, mount: string) {
  await page.goto(origin+mount+"docs/rust-conformance-tutorial/");
  const lab = page.locator("#rust-lab");
  const run = lab.getByRole("button",{name:"Check both workers"});
  const status = lab.getByRole("status");
  const result = lab.locator("#rust-result");
  const preview = page.locator(".guided-copy details");
  await run.evaluate(button=>{(button as HTMLButtonElement).click(); document.querySelector<HTMLButtonElement>("#rust-stop")!.click();});
  await expect(status).toHaveText("Cancelled.");
  await expect(run).toBeFocused();
  await lab.locator("select").selectOption("3");
  await run.press("Enter");
  await expect(result).toBeVisible({timeout:30000});
  await expect(result).toBeFocused();
  await expect(status).toContainText("retry");
  await expect(result.locator("li")).toHaveText([
    "submit · Never / Never","deliver · Once / Once","crash · Once / Once",
    "restart · Once / Once","deliver · Repeated / Once"
  ]);
  await expect(preview.locator("pre")).toContainText("Safe first disagrees at command 5");
  assert(await lab.evaluate(el=>el.scrollWidth<=el.clientWidth+1));
  await lab.locator("select").selectOption("5");
  await expect(preview).toBeHidden();
  await expect(result).toBeHidden();
  for (const target of ["matched","mismatch"] as const) {
    await page.evaluate(installRecordingProbe,target);
    try {
      await run.click();
      await expect(run).toBeEnabled({timeout:35000});
      assert.equal(await page.evaluate(()=>window.inboxSwap?.count),1);
      await expect(status).toContainText("Could not verify",{timeout:500});
      await expect(result).toBeHidden();
      await expect(preview).toBeHidden();
    } finally {
      await page.evaluate(restoreRecordingProbe);
    }
  }
  await run.evaluate(button=>{
    (button as HTMLButtonElement).click();
    document.querySelector<HTMLAnchorElement>("article a[download]")!.focus();
  });
  await expect(result).toBeVisible({timeout:30000});
  await expect(page.locator("article a[download]").first()).toBeFocused();
  await expect(status).toContainText("prediction matches");
  const altered = "**/rust-inbox-repaired-v1.json";
  await page.route(altered,route=>route.fulfill({contentType:"application/json",body:"{}"}));
  try {
    await run.click();
    await expect(status).toContainText("Could not verify");
    await expect(result).toBeHidden();
    await expect(preview).toBeHidden();
  } finally { await page.unroute(altered); }
}

function restoreRecordingProbe() {
  if (!window.inboxSwap) throw Error("Missing Inbox recording probe");
  Worker.prototype.postMessage = window.inboxSwap.post;
  delete window.inboxSwap;
}

// Preserve the packet digest so these cases still exercise the lesson's
// checks after transport validation. Each test requires one actual change.
function installRecordingProbe(change: Mutation) {
  function record(value: unknown): Record<string, unknown> | undefined {
    if (!value || typeof value !== "object" || Array.isArray(value)) return undefined;
    return value as Record<string, unknown>;
  }

  function fields(value: unknown): Record<string, unknown> {
    const result = record(value);
    if (!result) throw Error("Expected an Inbox receipt object");
    return result;
  }

  function list(value: unknown): unknown[] {
    if (!Array.isArray(value)) throw Error("Expected an Inbox receipt list");
    return value;
  }

  const verified = "check_verified" satisfies CheckRequest["operation"];
  const recording = "check_recording" satisfies RecordingRequest["operation"];
  const expectedStatus = (change === "matched" ? "matched" : "mismatch") satisfies RecordingReport["result"]["status"];
  const probe: InboxProbe = {post:Worker.prototype.postMessage, count:0};
  window.inboxSwap = probe;
  Worker.prototype.postMessage = function(this: TestWorker,input: unknown,...args: unknown[]) {
    const request = record(input);
    if (change === "scenario" && request?.["operation"] === verified && request["scenario"] === "Split") {
      probe.count++;
      this.question = JSON.stringify(input);
      this.substitution = probe;
      input = {...request,scenario:"Forgotten"};
    } else if (change === "recording" && request?.["operation"] === recording &&
        typeof request["recording"] === "string" && list(fields(JSON.parse(request["recording"]))["steps"]).length === 7) {
      probe.count++;
      input = {...request,recording:request["recording"]+" "};
    } else if (request?.["operation"] === recording && change !== "scenario" && change !== "recording") {
      const receive = this.onmessage;
      if (!receive) throw Error("Missing Inbox Worker reply handler");
      this.onmessage = async (event: MessageEvent<unknown>) => {
        const packet = record(event.data);
        const raw = packet?.["raw"];
        const reply = typeof raw === "string" && raw ? record(JSON.parse(raw)) : undefined;
        const result = record(record(reply?.["report"])?.["result"]);
        if (packet && result?.["status"] === expectedStatus) {
          if (change === "matched") {
            fields(list(fields(result["path"])["steps"])[0])["action"]="anotherAction";
          } else if (change === "array-like") {
            result["expected_examples"] = {0:list(result["expected_examples"])[0],length:1};
          } else if (change === "identity" || change === "mismatch") {
            const argument = fields(list(fields(result["observed"])["arguments"])[0]);
            fields(fields(argument["value"])["value"])["name"]="Second";
          } else {
            const examples = list(result["expected_examples"]);
            const example = fields(structuredClone(examples[0]));
            const inbox = list(example["fields"]).map(fields).find(field=>field["name"]==="inbox");
            fields(inbox?.["value"])["value"]=[];
            if (change === "alternative") examples.push(example);
            else examples[0]=example;
          }
          const changed = JSON.stringify(reply);
          packet["raw"] = changed;
          const hash = await crypto.subtle.digest("SHA-256",new TextEncoder().encode(changed));
          packet["presentation_sha256"] = Array.from(new Uint8Array(hash),
            byte=>byte.toString(16).padStart(2,"0")).join("");
          probe.count++;
        }
        receive.call(this,event);
      };
    }
    Reflect.apply(probe.post, this, [input, ...args]);
  };
}

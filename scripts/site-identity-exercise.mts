import {refreshLessonSummaries} from "./site-lesson-receipts.mts";
import { checkReading } from "./site-reading.mts";
import assert from "node:assert/strict";
import fs from "node:fs/promises";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page, Route} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {OrdinaryCheckReply} from "@workbench/ordinary-check-reply";
import type {ReplayReply} from "@workbench/replay-reply";
import type {ReplayRequest} from "@workbench/replay-request";

type CheckReport = Extract<OrdinaryCheckReply, {ok: true}>["report"];
type ReplayReport = Extract<ReplayReply, {ok: true}>["report"];
type InvitationProbe = {post: Worker["postMessage"]; count: number; other?: unknown};

declare global {
  interface Window {
    nativeFenceWorker?: typeof Worker;
    alteredFenceReply?: boolean;
    invitationReceipt?: InvitationProbe;
  }
}

// Inspect the transition itself. The same final state can hide an earlier write.
export async function investigateFence(page: Page, expect: typeof playwright.expect) {
  await checkReading(page, expect, "fencing");
  for (const id of ["investigate-the-handoff", "run-safety-positive-examples-and-broken-controls"]) {
    await expect(page.locator("#" + id)).toHaveCount(1);
  }
  const lab = page.locator("#fence-lab");
  const detail = lab.locator("#fence-detail");
  const start = lab.locator("#fence-run");
  await expect(start).toBeVisible();
  await start.evaluate(button => {
    (button as HTMLButtonElement).click();
    document.querySelector<HTMLButtonElement>("#fence-stop")!.click();
  });
  await expect(lab.getByRole("status")).toHaveText("Cancelled.");
  await expect(detail).toBeHidden();
  const validatorPath = "**/validate-worker-response.mjs";
  let resumeValidator!: () => void;
  let signalFetching!: () => void;
  let signalHandled!: () => void;
  let intercepted = false;
  const held = new Promise<void>(resolve => { resumeValidator = resolve; });
  const fetching = new Promise<void>(resolve => { signalFetching = resolve; });
  const handled = new Promise<void>(resolve => { signalHandled = resolve; });
  const holdValidator = async (route: Route) => {
    intercepted = true;
    signalFetching();
    await held;
    try { await route.continue(); }
    finally { signalHandled(); }
  };
  await page.route(validatorPath, holdValidator);
  try {
    await start.click();
    await Promise.race([
      fetching,
      page.waitForFunction(() => document.querySelector("#fence-run")!.getAttribute("aria-disabled") !== "true")
        .then(() => { throw Error("The cold run ended without requesting the Worker validator"); }),
    ]);
    await lab.locator("#fence-stop").click();
    await expect(lab.getByRole("status")).toHaveText("Cancelled.");
    await expect(start).toBeEnabled();
  } finally {
    resumeValidator();
    if (intercepted) await handled;
    await page.unroute(validatorPath, holdValidator);
  }
  await start.press("Enter");
  await expect(lab.getByRole("status")).toContainText("Five traces replayed");
  await expect(detail).toBeFocused();
  await expect(detail.locator("strong")).toBeInViewport();
  await expect(detail).toContainText("violation · 31 states · replay verified");
  await expect(detail).toContainText("State 3 → 4 · deliver(Alice) · stored Zero → One · applied Zero → One");
  await expect(detail).toContainText("acknowledged stays Zero · stale stays false");
  const bob = lab.getByRole("button", {name:"Can Bob still write?"});
  await bob.click();
  await expect(detail).toBeFocused();
  await expect(detail.locator("strong")).toBeInViewport();
  await expect(detail).toContainText("leaves their order open");
  const trace = await detail.locator("li").allTextContents();
  const write = trace.findIndex(line=>line.includes("deliver(Bob)"));
  expect(write).toBeGreaterThanOrEqual(0);
  expect(trace[write]).toContain("acknowledged stays Zero");
  expect(trace.findIndex(line=>line.includes("fence()"))).toBeGreaterThan(write);
  await detail.getByRole("button",{name:"Choose another question"}).press("Enter");
  await expect(bob).toBeFocused();
  await lab.getByRole("button", {name:"Does a durable fence protect Bob?"}).click();
  await expect(detail).toContainText("holds · 128 states");
  await lab.getByRole("button", {name:"What if storage restarts?"}).click();
  await expect(detail).toContainText("State 3 → 4 · fence() · stored Zero → Two");
  await expect(detail).toContainText("State 4 → 5 · restart() · stored Two → Zero");
  await expect(detail).toContainText("stale false → true");
  const preview = page.locator(".page-copy details");
  await expect(preview).toBeVisible();
  await expect(preview.locator("pre")).toContainText("VolatileFence / NoStaleWrites");
  await expect(preview.locator("pre")).toContainText("State 4 → 5 · restart() · stored Two → Zero");
  try {
    for (const field of ["stale", "envelope", "revision", "identity", "selection", "replay"] as const) {
      await page.evaluate(field => {
        function record(value: unknown): Record<string, unknown> | undefined {
          if (!value || typeof value !== "object" || Array.isArray(value)) return undefined;
          return value as Record<string, unknown>;
        }

        const check = "check" satisfies CheckReport["kind"];
        const replay = "replay" satisfies ReplayReport["kind"];
        const NativeWorker = window.nativeFenceWorker ??= window.Worker;
        window.alteredFenceReply = false;
        window.Worker = class extends NativeWorker {
          constructor(...args: ConstructorParameters<typeof Worker>) {
            super(...args);
            this.addEventListener("message", (event: MessageEvent<unknown>) => {
              if (!event.isTrusted || window.alteredFenceReply || typeof event.data !== "string") return;
              const envelope = record(JSON.parse(event.data));
              if (envelope?.["type"] !== "result") return;
              if (field === "stale") {
                window.alteredFenceReply = true;
                const stale = {...envelope,id:"previous",unexpected:true};
                this.dispatchEvent(new MessageEvent("message", {data: JSON.stringify(stale)}));
                return;
              }
              if (field === "envelope") {
                envelope["unexpected"] = true;
              } else if (field === "revision") {
                envelope["revision"] = 0;
              } else if (field === "identity") {
                envelope["id"] = null;
              } else {
                if (typeof envelope["response"] !== "string") throw Error("Missing Fencing reply");
                const reply = record(JSON.parse(envelope["response"]));
                const report = record(reply?.["report"]);
                if (!reply?.["ok"] || report?.["kind"] !== (field === "replay" ? replay : check)) return;
                if (field === "replay") report["unexpected"] = true;
                else {
                  const selection = record(report["selection"]);
                  if (!selection) throw Error("Missing Fencing selection");
                  selection["unexpected"] = true;
                }
                envelope["response"] = JSON.stringify(reply);
              }
              window.alteredFenceReply = true;
              event.stopImmediatePropagation();
              this.dispatchEvent(new MessageEvent("message", {data: JSON.stringify(envelope)}));
            });
          }
        };
      }, field);
      await start.click();
      await expect(lab.getByRole("status")).toContainText(field === "stale" ? "Five traces replayed" : "Could not verify");
      assert(await page.evaluate(() => window.alteredFenceReply), field);
      if (field !== "stale") await expect(detail).toBeHidden();
    }
  } finally {
    await page.evaluate(() => {
      if (!window.nativeFenceWorker) return;
      window.Worker = window.nativeFenceWorker;
      delete window.nativeFenceWorker;
      delete window.alteredFenceReply;
    });
  }
  await page.locator("#fence-data").evaluate(data => {
    const input: unknown = JSON.parse(data.textContent ?? "");
    if (!input || typeof input !== "object" || !("source" in input) || typeof input.source !== "string") {
      throw Error("Missing Fencing source fixture");
    }
    input.source += " ";
    data.textContent = JSON.stringify(input);
  });
  await start.click();
  await expect(lab.getByRole("status")).toContainText("Could not verify");
  await expect(detail).toBeHidden();
  await expect(preview).toBeHidden();
  await expect(preview.locator("pre")).toHaveText("");
  await page.locator("article").getByRole("link", {name: "Open the browser workbench"}).click();
  await expect(page.locator("#example")).toHaveValue("fencing");
  await expect(page.locator("#handoff-guide")).toHaveJSProperty("open",true);
  await expect(page.locator("#property")).toHaveValue("GrantAloneIsNotFence");
  await page.locator("#scenario").selectOption("Safe");
  await run(page, expect, "GrantAloneIsNotFence", "found");
  await run(page, expect, "GrantBlocksFirstOldWrite", "violation");
  await inspectState(page, expect, "3", {lease: "New", acknowledged: "Zero", applied: "Zero"});
  await inspectState(page, expect, "4", {lease: "New", acknowledged: "Zero", applied: "One"});
  await expect(page.locator("#selected-step")).toContainText("deliver(c=Alice)");
  await replay(page, expect);
  await run(page, expect, "NoStaleWrites", "holds");
  await page.locator("#scenario").selectOption("VolatileFence");
  await run(page, expect, "NoStaleWrites", "violation");
  await expect(page.locator("#step-index")).toHaveAttribute("max", "6");
  await replay(page, expect);
}

async function run(page: Page, expect: typeof playwright.expect, property: string, expected: string) {
  await page.locator("#property").selectOption(property);
  await page.locator("#run").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", expected);
}

async function replay(page: Page, expect: typeof playwright.expect) {
  await page.locator("#replay").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
}

export async function investigateInvitations(page: Page, expect: typeof playwright.expect, origin: string, mount: string) {
  const article = page.locator("article");
  await page.goto(origin + mount + "docs/");
  await article.getByRole("link", {name: "Can a revoked invitation work again?"}).click();
  const url = origin + mount + "docs/invitation-tutorial/";
  await expect(page).toHaveURL(url);
  const lab = article.locator("#invitation-lab");
  const start = lab.getByRole("button",{name:"Run all eight checks"});
  const detail = lab.locator("#invitation-detail");
  await start.evaluate(button=>{(button as HTMLButtonElement).click(); document.querySelector<HTMLButtonElement>("#invitation-stop")!.click();});
  await expect(start).toBeFocused();
  await expect(lab.getByRole("status")).toHaveText("Cancelled.");
  await start.press("Enter");
  await expect(lab.getByRole("status")).toContainText("Four traces replayed",{timeout:35000});
  await expect(detail).toBeFocused();
  await expect(detail.locator("li")).toHaveCount(8);
  const share = page.locator("#invitation-lab + .guided-copy summary");
  await share.press("Enter");
  await expect(page.locator(".page-copy summary")).toBeFocused();
  await expect(page.getByRole("button",{name:"Copy with guided results"})).toBeInViewport({ratio:1});
  for (let n = 1; n <= 8; n++) {
    const row = detail.locator("li").nth(n - 1);
    await expect(row).toContainText("Check " + n + " of 8");
    await expect(page.locator(".page-copy pre")).toContainText(await row.innerText());
  }
  for (const finding of ["AccountMatch · SomeInvitationWasPending · holds",
    "presentOld() · old Revoked → Accepted · new Pending → Pending",
    "presentOld() · old Revoked → Accepted · new Unissued → Unissued",
    "AccountBlock · FreshApprovalAfterRevocation · unreachable",
    "Exact · FreshApprovalAfterRevocation · found · State 3 → 4 · presentNew() · old Revoked → Revoked · new Pending → Accepted"])
    await expect(detail).toContainText(finding);
  assert(await lab.evaluate(el=>el.scrollWidth<=el.clientWidth+1));
  const preview = page.locator(".page-copy details");
  await expect(preview.locator("pre")).toContainText("presentOld()");
  await page.evaluate(refreshLessonSummaries);
  // Keep the genuine witness but swap its receipt after it leaves the worker.
  for (const field of ["trace_sha256","work","work_limit","policy","check_work","both_witnesses"] as const) {
    await page.evaluate(field=>{
      function fields(value: unknown): Record<string, unknown> {
        if (!value || typeof value !== "object" || Array.isArray(value)) throw Error("Expected an invitation receipt");
        return value as Record<string, unknown>;
      }

      function resultAt(rows: unknown, index: number) {
        if (!Array.isArray(rows)) throw Error("Missing invitation receipt rows");
        return fields(fields(fields(rows[index])["report"])["result"]);
      }

      const replay = "replay" satisfies ReplayRequest["operation"];
      const probe: InvitationProbe = {post:Worker.prototype.postMessage,count:0};
      window.invitationReceipt = probe;
      Worker.prototype.postMessage = function(input: unknown,...args: unknown[]) {
        const operation = input && typeof input === "object" && "operation" in input ? input.operation : undefined;
        const check = field === "policy" || field === "check_work";
        if (field === "both_witnesses" && (operation === "check_all" || operation === replay)) {
          const receive = this.onmessage;
          if (!receive) throw Error("Missing invitation Worker handler");
          this.onmessage = (event: MessageEvent<unknown>)=>{
            const data = fields(event.data);
            if (operation === "check_all") {
              probe.other = fields(resultAt(data["rows"],6)["evidence"])["witness"];
              fields(resultAt(data["rows"],1)["evidence"])["witness"] = probe.other;
              probe.count++;
            } else if (probe.count === 1) {
              fields(data["report"])["witness"] = probe.other;
              probe.count++;
            }
            receive.call(this,event);
          };
        } else if (operation === (check ? "check_all" : replay)) {
          const receive = this.onmessage;
          if (!receive) throw Error("Missing invitation Worker handler");
          this.onmessage = (event: MessageEvent<unknown>)=>{
            const data = fields(event.data);
            if (check) {
              const match = resultAt(data["rows"],1);
              if (field === "policy") {
                const exact = resultAt(data["rows"],0);
                fields(match["selection"])["bindings"] = fields(exact["selection"])["bindings"];
              } else fields(fields(match["evidence"])["stats"])["work"] = "500001";
            } else if (field === "work_limit") data["work_limit"] = "500001";
            else fields(data["report"])[field] = field === "work" ? "500001" : "0".repeat(64);
            probe.count++;
            receive.call(this,event);
          };
        }
        Reflect.apply(probe.post,this,[input,...args]);
      };
    },field);
    try {
      await start.click();
      await expect(lab.getByRole("status")).toContainText("Unresolved");
      assert.equal(await page.evaluate(()=>window.invitationReceipt?.count),field === "both_witnesses" ? 2 : 1);
      await expect(detail).toBeHidden();
      await expect(preview).toBeHidden();
      await expect(share).toBeHidden();
      await expect(preview.locator("pre")).toHaveText("");
    } finally {
      await page.evaluate(()=>{
        if (!window.invitationReceipt) return;
        Worker.prototype.postMessage = window.invitationReceipt.post;
        delete window.invitationReceipt;
      });
    }
  }
  const path = "**/workbench/examples/invitation-reissue.model";
  await page.route(path,route=>route.fulfill({body:"model Changed {}"}));
  await start.click();
  await expect(lab.getByRole("status")).toContainText("Unresolved");
  await expect(detail).toBeHidden();
  await expect(preview).toBeHidden();
  await expect(preview.locator("pre")).toHaveText("");
  await page.unroute(path);
  const pending = page.waitForEvent("download");
  await article.getByRole("link", {name: "invitation model"}).click();
  const download = await pending;
  const buffer = await fs.readFile(await download.path());
  assert.deepEqual(buffer, await fs.readFile(new URL("../examples/authorization-scale/invitation_reissue.model", import.meta.url)));
  await article.getByRole("link", {name: "browser workbench"}).click();
  await expect(page.locator("#run")).toBeEnabled();
  await expect(page.locator("#example")).toHaveValue("invitation-reissue");
  await expect(page.locator("#property")).toHaveValue("OnlyPresentedPending");
  await expect(page.locator(".cm-content")).toContainText("model InvitationReissue");
  const scenario = page.locator("#scenario");
  await scenario.selectOption("AccountMatch");
  await run(page, expect, "SomeInvitationWasPending", "holds");
  await run(page, expect, "OnlyPresentedPending", "violation");
  await inspectState(page, expect, "3", {oldToken: "Revoked", newToken: "Pending"});
  await inspectState(page, expect, "4", {oldToken: "Accepted", newToken: "Pending"});
  await expect(page.locator("#selected-step")).toContainText("presentOld()");
  await page.getByRole("button", {name: "Show guard for presentOld", exact: true}).click();
  await expect.poll(()=>page.evaluate(()=>window.getSelection()!.toString())).toContain("policy == AnyPending");
  const back = page.getByRole("button", {name: "Back to step 4", exact: true});
  await expect(back).toBeInViewport({ratio: 1});
  await expect.poll(()=>page.evaluate(()=>{
    const guard = window.getSelection()!.getRangeAt(0).getBoundingClientRect();
    const editor = document.querySelector(".cm-scroller")!.getBoundingClientRect();
    const nav = document.querySelector(".investigation-links")!.getBoundingClientRect();
    return guard.top >= Math.max(nav.bottom, 0, editor.top) && guard.bottom <= Math.min(innerHeight, editor.bottom);
  })).toBe(true);
  await back.click();
  await expect(page.locator("#selected-step")).toBeFocused();
  await replay(page, expect);
  await scenario.selectOption("NoPendingCheck");
  await run(page, expect, "SomeInvitationWasPending", "violation");
  await inspectState(page, expect, "2", {oldToken: "Revoked", newToken: "Unissued"});
  await inspectState(page, expect, "3", {oldToken: "Accepted", newToken: "Unissued"});
  await replay(page, expect);
  for (const [policy, result] of [["AccountBlock", "unreachable"], ["Exact", "found"]] as const) {
    await scenario.selectOption(policy);
    await run(page, expect, "OnlyPresentedPending", "holds");
    await run(page, expect, "FreshApprovalAfterRevocation", result);
  }
  await inspectState(page, expect, "4", {oldToken: "Revoked", newToken: "Accepted"});
  await expect(page.locator("#selected-step")).toContainText("presentNew()");
  await replay(page, expect);
  await page.goto(url);
  await article.getByRole("link", {name: "investigate a delayed write"}).click();
  await expect(page).toHaveURL(origin + mount + "docs/fencing/");
}

async function inspectState(page: Page, expect: typeof playwright.expect, index: string, fields: Record<string, string>) {
  const step = page.locator("#step-index");
  await step.fill(index);
  await step.press("Tab");
  await expect(page.locator("#selected-step")).toContainText(index + ". ");
  const state = page.locator(".witness details").filter({hasText: "Full state"});
  if (!(await state.locator("dl").isVisible())) await state.locator("summary").click();
  for (const [field, value] of Object.entries(fields)) {
    await expect(state.getByText(field, {exact: true}).locator("xpath=following-sibling::dd[1]")).toHaveText(value);
  }
}

import assert from "node:assert/strict";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Locator, Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {OrdinaryCheckReply} from "@workbench/ordinary-check-reply";
import type {ReplayReply} from "@workbench/replay-reply";
import type {VerifiedCheckReply} from "@workbench/verified-check-reply";

type VerifiedResult = Extract<VerifiedCheckReply, {ok: true}>["report"]["result"];
// Both reports use the Rust CheckStatistics type. Verified evidence exposes its stats as unknown.
type CheckStats = Extract<OrdinaryCheckReply, {ok: true}>["report"]["stats"];
type ReplayReport = Extract<ReplayReply, {ok: true}>["report"];
type Field = "action" | "property" | "work";

declare global {
  interface Window {
    swapReceipt?: {worker: typeof Worker; count: number};
    refreshingSummaries?: boolean;
  }
}

// A check and replay can agree with each other and still disagree with the
// actual trace. Corrupt both after verification and leave the trace intact.
export async function rejectUnboundLesson(
  page: Page, expect: typeof playwright.expect, button: Locator, lab: Locator, output: Locator, field: Field = "action",
) {
  await page.evaluate(refreshLessonSummaries);
  await page.evaluate(field => {
    const observation = {worker: Worker, count: 0};
    window.swapReceipt = observation;

    function record(value: unknown): value is Record<string, unknown> {
      return typeof value === "object" && value !== null && !Array.isArray(value);
    }

    function alterWitness(witness: unknown) {
      if (!record(witness)) throw Error("Missing lesson witness");
      const steps = witness["steps"];
      if (!Array.isArray(steps) || !record(steps[0])) throw Error("Missing first lesson witness step");
      const action: ReplayReport["witness"]["steps"][number]["action"] = "unverified";
      steps[0]["action"] = action;
    }

    window.Worker = class extends observation.worker {
      constructor(...args: ConstructorParameters<typeof Worker>) {
        super(...args);
        this.addEventListener("message", ({data}: MessageEvent<unknown>) => {
          if (!record(data) || !record(data["report"])) return;
          const report = data["report"];
          if (data["status"] === "checked" && report["kind"] === "verified_check") {
            const result = report["result"];
            if (!record(result)) throw Error("Missing verified lesson result");
            if (field === "property") {
              const selection = result["selection"];
              if (!record(selection)) throw Error("Missing lesson selection");
              const property: VerifiedResult["selection"]["property"] = "Another";
              selection["property"] = property;
            } else {
              const evidence = result["evidence"];
              if (!record(evidence)) throw Error("Missing verified lesson evidence");
              if (field === "work") {
                const stats = evidence["stats"];
                if (!record(stats)) throw Error("Missing lesson statistics");
                const work: CheckStats["work"] = "5000001";
                stats["work"] = work;
              } else {
                alterWitness(evidence["witness"]);
              }
            }
          } else if (field === "action" && data["status"] === "valid_replay") {
            alterWitness(report["witness"]);
          } else return;
          observation.count++;
        });
      }
    };
  }, field);
  try {
    await button.click();
    await expect(lab.getByRole("status")).not.toContainText("Checking", {timeout: 35000});
    await expect(lab.getByRole("status")).toContainText(/Unresolved|Could not verify/, {timeout: 500});
    assert.equal(await page.evaluate(() => window.swapReceipt?.count), field === "action" ? 2 : 1);
    await expect(output).toBeHidden();
    await expect(page.locator(".page-copy details")).toBeHidden();
    await expect(page.locator(".page-copy pre")).toBeEmpty();
  } finally {
    await page.evaluate(() => {
      if (!window.swapReceipt) throw Error("Missing lesson receipt interception");
      window.Worker = window.swapReceipt.worker;
      delete window.swapReceipt;
    });
  }
}

// Install before a lesson's deliberate message edits. Preserve a matching
// transport digest so a missing lesson-specific check still fails the test.
// Workers are single-use. The wrapper sits immediately before the page's
// original handler, after any test listeners or replacement handler.
export function refreshLessonSummaries() {
  if (window.refreshingSummaries) return;
  window.refreshingSummaries = true;
  window.Worker = class extends Worker {
    declare question?: string;
    declare substitution?: {refreshed?: boolean};

    postMessage(input: unknown, transferOrOptions?: Transferable[] | StructuredSerializeOptions) {
      this.question ??= JSON.stringify(input);
      if (Array.isArray(transferOrOptions)) super.postMessage(input, transferOrOptions);
      else super.postMessage(input, transferOrOptions);
    }

    get onmessage(): Worker["onmessage"] { return super.onmessage; }
    set onmessage(receive: Worker["onmessage"]) {
      if (this.onmessage || !receive) {
        super.onmessage = receive;
        return;
      }
      super.onmessage = async (event: MessageEvent<unknown>) => {
        const packet = event.data;
        if (typeof packet === "object" && packet !== null && "summary_sha256" in packet) {
          const {summary_sha256, ...result} = packet;
          if (typeof summary_sha256 === "string" && summary_sha256) {
            if (this.substitution) this.substitution.refreshed = true;
            const bytes = new TextEncoder().encode(this.question + "\n" + JSON.stringify(result));
            const hash = await crypto.subtle.digest("SHA-256", bytes);
            packet.summary_sha256 = Array.from(new Uint8Array(hash),
              byte => byte.toString(16).padStart(2, "0")).join("");
          }
        }
        receive.call(this, event);
      };
    }
  };
}

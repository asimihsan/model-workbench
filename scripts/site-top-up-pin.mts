import assert from "node:assert/strict";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Locator, Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {VerifiedCheckToolArguments} from "@workbench/verified-check-tool-arguments";

interface PinTest {
  post: Worker["postMessage"];
  verdict?: unknown;
  reason?: unknown;
  refreshed?: boolean;
}

interface TestWorker extends Worker {
  question?: string;
  substitution?: PinTest;
}

declare global {
  interface Window {
    pinTest?: PinTest;
  }
}

// A real passing configuration must never stand in for full-scenario safety.
export async function rejectPinnedTopUp(
  page: Page, expect: typeof playwright.expect, run: (message: string) => Promise<void>,
  trace: Locator, preview: Locator, source: string,
) {
  await page.evaluate(async source => {
    function record(value: unknown): Record<string, unknown> | undefined {
      if (!value || typeof value !== "object" || Array.isArray(value)) return undefined;
      return value as Record<string, unknown>;
    }

    const toolPath = new URL("../../workbench/webmcp.js",location.href).href;
    const module: unknown = await import(toolPath);
    const executeTool = record(module)?.["executeTool"];
    if (typeof executeTool !== "function") throw Error("Missing verified check tool");
    const request = {source,scenario:"Kiosk",property:"Paid",solver:"auto",work_limit:"5000000"} satisfies VerifiedCheckToolArguments;
    const checked: unknown = await executeTool("check_verified",request);
    const instance = record(record(checked)?.["report"])?.["instance_artifact"];
    if (typeof instance !== "string" || !instance) throw Error("Missing paid configuration");

    const probe: PinTest = {post:Worker.prototype.postMessage};
    window.pinTest = probe;
    Worker.prototype.postMessage = function(this: TestWorker, input: unknown, ...args: unknown[]) {
      const packet = record(input);
      if (packet?.["operation"] === "check_verified") {
        // Keep the original question for the test digest. The lesson
        // must independently reject the real pinned result.
        this.question = JSON.stringify(input);
        this.substitution = probe;
        input = {...packet,instance};
        this.addEventListener("message", ({data}: MessageEvent<unknown>) => {
          const result = record(record(record(data)?.["report"])?.["result"]);
          probe.verdict = result?.["verdict"];
          probe.reason = record(result?.["solver"])?.["reason"];
        });
      }
      Reflect.apply(probe.post, this, [input, ...args]);
    };
  },source);
  try {
    await run("Could not verify");
    assert.equal(await page.evaluate(() => window.pinTest?.refreshed),true);
    assert.deepEqual(await page.evaluate(() => [window.pinTest?.verdict,window.pinTest?.reason]),
      ["holds","pinned_configuration"]);
    await expect(trace).toBeHidden();
    await expect(preview).toBeHidden();
  } finally {
    await page.evaluate(() => {
      if (!window.pinTest) throw Error("Missing pinned lesson interception");
      Worker.prototype.postMessage = window.pinTest.post;
      delete window.pinTest;
    });
  }
}

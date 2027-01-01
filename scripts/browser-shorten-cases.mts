import {readFileSync} from "node:fs";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Locator, Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckRequest} from "@workbench/check-request";
import type {ReplayRequest} from "@workbench/replay-request";

type VerifiedCheck = Extract<CheckRequest, {operation: "check_verified"}>;
type ShortenRequest = Extract<ReplayRequest, {operation: "shorten_loop"}>;

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  ready(page: Page, route: string): Promise<void>;
  run(page: Page, outcome: string): Promise<void>;
}

export function registerShorteningCases({test, expect, ready, run}: Hooks) {
  test("shorten the Fair Lock loop without replacing the seven-step witness", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/nested/workbench/?example=fair-lock");
    await run(page,"violation");
    await page.locator("#step-index").fill("6");
    await page.locator("#step-index").press("Tab");
    const shorten = page.getByRole("button",{name:"Shorten repeated loop"});
    await shorten.click();
    const panel=page.locator(".replay-diagram");
    await expect(panel).toContainText("Reduced 7 steps to 4");
    await expect(panel).toContainText("A shorter path may exist");
    await expect(page.locator("#step-index")).toHaveValue("6");
    const capture=async (button: Locator, filename?: string)=>{
      const download=page.waitForEvent("download");
      await button.click();
      const file=await download;
      if(filename) expect(file.suggestedFilename()).toBe(filename);
      return readFileSync(await file.path(),"utf8");
    };
    const trace=await capture(panel.getByRole("button",{name:"Save shorter trace"}),"shorter.trace.json");
    await page.locator(".advanced summary").click();
    function tracePayload(text: string) {
      const envelope: unknown = JSON.parse(text);
      if (!envelope || typeof envelope !== "object" || !("payload" in envelope)) throw Error("Missing trace payload");
      const {payload} = envelope;
      if (!payload || typeof payload !== "object" || !("witness" in payload)) throw Error("Missing trace witness");
      const {witness} = payload;
      if (!witness || typeof witness !== "object" || !("steps" in witness) || !Array.isArray(witness.steps)) {
        throw Error("Missing trace steps");
      }
      return {...payload,witness:{...witness,steps:witness.steps}};
    }
    const original=tracePayload(await capture(page.locator("#save-trace")));
    const kept=tracePayload(trace);
    expect(original.witness.steps.length).toBe(7);
    expect(kept).toEqual({...original,witness:{...original.witness,steps:original.witness.steps.slice(0,4)}});
    await page.locator("#trace-file").setInputFiles({name:"shorter.trace.json",mimeType:"application/json",buffer:Buffer.from(trace)});
    await expect(page.locator("#stale-result")).toBeVisible();
    await expect(panel).toHaveCount(0);
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
    await expect(page.locator("#check-evidence")).toBeFocused({timeout:2000});
    await expect(page.locator("#verdict")).toBeInViewport({ratio:1});
    await shorten.click();
    await expect(panel).toContainText("No exact loop repetition found");
    await expect(panel.getByRole("button",{name:"Save shorter trace"})).toHaveCount(0);
  });

  test("loop shortening limits the final tool result without double escaping", async ({page}) => {
    await ready(page,"/nested/workbench/?example=fair-lock");
    const [headroom,nearLimit,oversized]=await page.evaluate(async()=>{
      const path = "./webmcp.js";
      const tools: unknown = await import(path);
      if (!tools || typeof tools !== "object" || !("executeTool" in tools) || typeof tools.executeTool !== "function") {
        throw Error("Missing packaged shortening tool");
      }
      const {executeTool} = tools;
      function record(input: unknown): input is Record<string, unknown> {
        return !!input && typeof input === "object" && !Array.isArray(input);
      }
      const source=await (await fetch("./examples/fair-lock/fair_lock.model")).text();
      const work_limit="5000000";
      const check = {source,scenario:"Weak",property:"NoStarvation",solver:"auto"} satisfies
        Pick<VerifiedCheck,"source" | "scenario" | "property" | "solver">;
      const checked: unknown = await executeTool("check_verified",{...check,work_limit});
      if (!record(checked) || !record(checked["report"]) || typeof checked["report"]["trace"] !== "string") {
        throw Error("Missing checked trace");
      }
      const originalTrace = checked["report"]["trace"];
      const encoder=new TextEncoder();
      const measure=async (copies: number)=>{
        const trace: unknown = JSON.parse(originalTrace);
        if (!record(trace) || !record(trace["payload"])) throw Error("Missing trace payload");
        const payload = trace["payload"];
        const lasso = payload["lasso"];
        const witness = payload["witness"];
        if (!record(lasso) || typeof lasso["loop_start"] !== "number" || !record(witness) || !Array.isArray(witness["steps"])) {
          throw Error("Missing repeating trace witness");
        }
        const steps: unknown[] = witness["steps"];
        const period=steps.slice(1,4);
        steps.splice(1,0,...Array.from({length:copies},()=>period).flat());
        lasso["loop_start"]+=copies*period.length;
        const hash=await crypto.subtle.digest("SHA-256",encoder.encode(JSON.stringify(payload)));
        trace["sha256"]=Array.from(new Uint8Array(hash),b=>b.toString(16).padStart(2,"0")).join("");
        const request = {source,trace:JSON.stringify(trace),work_limit} satisfies Pick<ShortenRequest,"source" | "trace" | "work_limit">;
        const result: unknown = await executeTool("shorten_loop",request);
        if (!record(result)) throw Error("Missing shortening reply");
        const report = result["report"];
        const outcome = record(report) ? report["outcome"] : undefined;
        return {status:result["status"],bytes:encoder.encode(JSON.stringify(result)).length,
          steps:record(outcome) ? outcome["retained_steps"] : undefined};
      };
      return [await measure(30),await measure(41),await measure(42)] as const;
    });
    expect(headroom).toMatchObject({status:"shortened",steps:94});
    expect(headroom.bytes).toBeLessThanOrEqual(65536);
    expect(nearLimit).toMatchObject({status:"shortened",steps:127});
    expect(nearLimit.bytes).toBeGreaterThan(65000);
    expect(nearLimit.bytes).toBeLessThanOrEqual(65536);
    expect(oversized.status).toBe("output_limit");
  });
}

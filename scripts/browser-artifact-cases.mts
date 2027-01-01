import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {ReplayRequest} from "@workbench/replay-request";
import type {VerifiedCheckReply} from "@workbench/verified-check-reply";

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  ready(page: Page, route: string): Promise<void>;
  run(page: Page, outcome: string): Promise<void>;
}

declare global {
  interface Window {
    traceParses?: number;
    releaseDigest?: () => void;
    digestPending?: boolean;
  }
}

export function registerArtifactCases({test, expect, ready, run}: Hooks) {
  for (const diagram of [false, true]) {
    const artifact = diagram ? "diagram" : "shorter trace";
    test(`a substituted ${artifact} cannot be downloaded or returned by the tool`, async ({page}) => {
      await page.route("**/tool-worker.js",async route=>{
        const worker=await route.fetch();
        await route.fulfill({response:worker,body:(await worker.text())+`
          const sendPacket=self.postMessage.bind(self);
          let original;
          self.addEventListener("message",e=>{ original=e.data.trace; });
          self.postMessage=packet=>{
            const response=packet.raw ? JSON.parse(packet.raw) : packet;
            if(response.report?.kind==="replay_diagram_v1"){
              response.report.mermaid=response.report.mermaid.replace("replayed ", "replayed WrongClaim ");
              if(packet.raw) packet.raw=JSON.stringify(response);
            }
            if(response.report?.outcome?.status==="shortened"){
              response.report.outcome.trace=original;
              if(packet.raw) packet.raw=JSON.stringify(response);
            }
            sendPacket(packet);
          };
        `});
      });
      await ready(page,"/nested/workbench/?example=fair-lock");
      await run(page,"violation");
      await page.locator(diagram ? "#draw-replay" : "#shorten-loop").click();
      await expect.soft(page.locator(".replay-diagram")).toContainText(
        diagram ? "Diagram unavailable" : "Loop shortening unavailable",{timeout:5000});
      await expect.soft(page.locator(".replay-diagram iframe, .replay-diagram pre")).toHaveCount(0,{timeout:500});
      await expect.soft(page.getByRole("button",{name:diagram ? "Save Mermaid" : "Save shorter trace"})).toHaveCount(0,{timeout:500});
      const result=await page.evaluate(async operation=>{
        const tools: unknown = await import(new URL("./webmcp.js",location.href).href);
        const validator: unknown = await import(new URL("./validate-verified-check-reply.mjs",location.href).href);
        if (!tools || typeof tools !== "object" || !("executeTool" in tools) || typeof tools.executeTool !== "function" ||
            !validator || typeof validator !== "object" || !("default" in validator) || typeof validator.default !== "function") {
          throw Error("Missing packaged artifact smoke interfaces");
        }
        const {executeTool}=tools;
        const validate = validator.default;
        const matchesReply = (reply: unknown): reply is VerifiedCheckReply => validate(reply) === true;
        const source=await (await fetch("./examples/fair-lock/fair_lock.model")).text();
        const work_limit="5000000";
        const checked: unknown = await executeTool("check_verified",{source,scenario:"Weak",property:"NoStarvation",solver:"auto",work_limit});
        if (typeof checked !== "object" || checked === null || !("report" in checked)) {
          throw Error("Invalid verified fixture reply");
        }
        const envelope = {ok:true,report:checked.report};
        if (!matchesReply(envelope) || !envelope.ok || typeof envelope.report.trace !== "string") {
          throw Error("Missing verified fixture trace");
        }
        const request = {source,trace:envelope.report.trace,work_limit} satisfies Pick<ReplayRequest,"source" | "trace" | "work_limit">;
        const result: unknown = await executeTool(operation,request);
        return result;
      },diagram ? "replay_diagram" : "shorten_loop");
      expect(result).toEqual({status:"execution_error"});
    });
  }

  test("a cancelled diagram cannot return while the receipt is being verified", async ({page}) => {
    await ready(page,"/?example=rollback");
    await run(page,"violation");
    await page.evaluate(() => {
      const digest = crypto.subtle.digest.bind(crypto.subtle);
      const parse = JSON.parse;
      window.traceParses = 0;
      JSON.parse = (text,...args) => {
        if (typeof text === "string" && text.includes('"witness"')) window.traceParses = (window.traceParses ?? 0) + 1;
        return parse(text,...args);
      };
      const pause = new Promise<void>(resolve => { window.releaseDigest = resolve; });
      crypto.subtle.digest = async (...args) => {
        if (new TextDecoder().decode(args[1]).includes('"replay_diagram_v1"')) {
          window.digestPending = true;
          await pause;
        }
        return digest(...args);
      };
    });
    const draw = page.locator("#draw-replay");
    await draw.click();
    await page.waitForFunction(() => window.digestPending);
    await page.getByRole("button",{name:"Cancel diagram"}).click();
    await page.evaluate(() => {
      if (!window.releaseDigest) throw Error("Missing pending diagram digest");
      window.releaseDigest();
    });
    const panel = page.locator(".replay-diagram");
    await expect(panel).toHaveText("Diagram cancelled.");
    await draw.click();
    await expect(panel).toContainText("Replayed 4 steps");
    await expect(panel.locator("iframe")).toHaveCount(1);
    expect(await page.evaluate(() => window.traceParses)).toBe(0);
  });
}

import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {DescribeRequest} from "@workbench/describe-request";

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  run(page: Page, outcome: string): Promise<void>;
}
type Mutation = "missing" | "string" | "kind" | "empty" | "both";

declare global {
  interface Window {
    damage?: Mutation | null;
    retryEvents?: string[];
    retryId?: string | null;
    observeRetry?: boolean;
    resumeRetry?: () => void;
    reads?: {operation: string}[];
    expireRead?: () => void;
    resumeRead?: () => void;
  }
}

// Declaration discovery must recover independently of a verification run.
export function registerChoiceCases({test, expect, run}: Hooks) {
  test("malformed declaration envelopes cannot replace a verified result", async ({page})=>{
    await page.addInitScript(`(()=>{
      window.retryEvents = [];
      window.Worker = class extends Worker {
        postMessage(text,...rest) {
          if (window.observeRetry && typeof text === "string") {
            const {id,request} = JSON.parse(text);
            if (JSON.parse(request).operation === "describe") {
              window.retryId = id;
              window.retryEvents.push("posted");
            }
          }
          return super.postMessage(text,...rest);
        }
        set onmessage(handler) {
          super.onmessage = handler && (event=>{
            const packet = JSON.parse(event.data);
            if (window.observeRetry && (packet.type === "ready" || packet.id === window.retryId)) {
              window.retryEvents.push(packet.type);
              if (packet.type === "result") {
                window.observeRetry = false;
                window.resumeRetry = () => handler(event);
                return;
              }
            }
            if (window.damage && packet.type === "result") {
              const result = JSON.parse(packet.response);
              if (result.report?.description) {
                switch (window.damage) {
                  case "missing": delete result.ok; break;
                  case "string": result.ok = "true"; break;
                  case "kind": result.report.kind = "check"; break;
                  case "empty": result.ok = false; delete result.report; break;
                  case "both": result.error = {kind:"input", message:"wrong"}; break;
                }
                window.damage = null;
                packet.response = JSON.stringify(result);
                return handler(new MessageEvent("message",{data:JSON.stringify(packet)}));
              }
            }
            handler(event);
          });
        }
      };
    })();`);
    await page.goto("/?example=backup-upload");
    await run(page,"holds");
    for (const mutation of (["missing","string","kind","empty","both"] satisfies Mutation[])) {
      await page.evaluate(value=>{window.damage=value;},mutation);
      await page.getByRole("button",{name:"Refresh choices"}).click();
      const retry = page.getByRole("button",{name:"Retry loading choices"});
      await expect(retry).toBeVisible({timeout:3000});
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","holds");
      // Separate worker startup from UI recovery. Hold the genuine reply
      // so even a fast worker exercises the interval with a pending retry.
      await page.evaluate(()=>{
        window.retryEvents = [];
        window.retryId = null;
        window.observeRetry = true;
      });
      await retry.click();
      const progress = () => page.evaluate(()=>({
        events:window.retryEvents ?? [],
        status:document.querySelector("#transport-status")?.textContent,
        held:typeof window.resumeRetry === "function"
      }));
      // Allow the worker's own 30-second watchdog to report a lost read.
      await expect.poll(progress,{timeout:32000,message:"Retry after "+mutation})
        .toMatchObject({held:true});
      expect((await progress()).events.filter(e=>e!=="ready")).toEqual(["posted","started","result"]);
      await expect(page.locator("#run")).toBeDisabled();
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","holds");
      await page.evaluate(()=>{
        const resume = window.resumeRetry;
        if (!resume) throw Error("Missing held retry reply");
        delete window.resumeRetry;
        resume();
      });
      await expect(page.locator("#run")).toBeEnabled({timeout:3000});
      await expect(retry).toHaveCount(0);
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","holds");
    }
  });

  test("invalid declaration evidence permits a clean retry", async ({page})=>{
    await page.addInitScript(`(()=>{
      let corrupted = false;
      window.Worker = class extends Worker {
        set onmessage(handler) {
          super.onmessage = handler && (event=>{
            const packet = JSON.parse(event.data);
            if (!corrupted && packet.type === "result") {
              const result = JSON.parse(packet.response);
              if (result.report?.description) {
                corrupted = true;
                result.report.variables = false;
                packet.response = JSON.stringify(result);
                return handler(new MessageEvent("message",{data:JSON.stringify(packet)}));
              }
            }
            handler(event);
          });
        }
      };
    })();`);
    await page.goto("/?example=backup-upload");
    await expect(page.locator("#transport-status")).toContainText("Invalid state variable list");
    await expect(page.locator("#run")).toBeDisabled();
    const retry = page.getByRole("button",{name:"Retry loading choices"});
    await expect(retry).toBeVisible({timeout:3000});
    await retry.click();
    await expect(page.locator("#run")).toBeEnabled();
    await expect(retry).toHaveCount(0);
    await run(page,"holds");
  });

  test("worker construction failure allows retry and retires the prompt on a new selection", async ({page})=>{
    await page.addInitScript(`(()=>{
      const WorkerImpl = window.Worker;
      let attempts = 0;
      window.Worker = class extends WorkerImpl {
        constructor(url, options) {
          if (String(url).endsWith("engine-worker.js") && ++attempts <= 2) {
            throw new Error("Worker temporarily unavailable");
          }
          super(url,options);
        }
      };
    })();`);
    await page.goto("/?example=backup-upload");
    const retry = page.getByRole("button",{name:"Retry loading choices"});
    await expect(page.locator("#transport-status")).toContainText("Worker temporarily unavailable");
    await expect(retry).toBeVisible({timeout:3000});
    await retry.click();
    await expect(retry).toBeVisible();
    await expect(page.locator("#verdict")).toHaveCount(0);
    await page.locator("#example").selectOption("fencing");
    await expect(retry).toHaveCount(0);
    await expect(page.locator("#property")).toHaveValue("NoStaleWrites");
    await run(page,"holds");
  });

  for (const timeout of [false, true]) {
    test(timeout ? "stalled declaration recovery retries only the current source" :
      "repeat refresh keeps the same declaration request alive", async ({page}) => {
      await page.setViewportSize({width:390,height:844});
      await page.addInitScript(`(()=>{
        const post = Worker.prototype.postMessage;
        const schedule = window.setTimeout.bind(window);
        window.reads = [];
        Worker.prototype.postMessage = function(message,...args){
          if (typeof message === "string") {
            const query = JSON.parse(JSON.parse(message).request);
            window.reads.push(query);
            if (query.operation === "describe" && window.reads.length === 1) {
              window.resumeRead = ()=>post.call(this,message,...args);
              return;
            }
          }
          return post.call(this,message,...args);
        };
        window.setTimeout = (callback,delay,...args)=>{
          if (window.resumeRead && !window.expireRead && delay === 30000 &&
              typeof callback?._wbg_cb_unref === "function") {
            window.expireRead = ()=>callback(...args);
            return schedule(()=>{},60000);
          }
          return schedule(callback,delay,...args);
        };
      })();`);
      await page.goto("/?example=backup-upload");
      await page.waitForFunction(()=>typeof window.expireRead === "function");
      const retry = page.getByRole("button",{name:"Retry loading choices"});
      if (timeout) {
        await page.evaluate(()=>{
          if (!window.expireRead) throw Error("Missing held read timer");
          window.expireRead();
        });
        await expect(page.locator("#transport-status")).toContainText("loading choices",{timeout:2500});
        await expect(page.locator("#transport-status")).not.toContainText("work limit");
        await expect(page.locator("#verdict")).toHaveCount(0);
        await expect(page.locator("#run")).toBeDisabled();
        await page.getByRole("button",{name:"Inspect dependencies"}).click();
        await expect(page.locator("#dependency-report")).toBeVisible();
        await expect(retry).toBeVisible({timeout:3000});
        await retry.click();
      } else {
        await page.getByRole("button",{name:"Refresh choices"}).click();
        expect(await page.evaluate(()=>window.reads?.length)).toBe(1);
        await page.evaluate(()=>{
          if (!window.resumeRead) throw Error("Missing held declaration request");
          window.resumeRead();
        });
      }
      await expect(page.locator("#run")).toBeEnabled();
      await expect(retry).toHaveCount(0);
      await expect(page.locator("#property")).toHaveValue("BackupFinishes");
      const describe: DescribeRequest["operation"] = "describe";
      const reads = await page.evaluate(operation=>window.reads?.filter(r=>r.operation===operation),describe);
      if (!reads?.length) throw Error("Missing recorded declaration request");
      expect(reads).toEqual(timeout ? [reads[0],reads[0]] : [reads[0]]);
      await run(page,"holds");
    });
  }
}

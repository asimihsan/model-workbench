import {readFileSync} from "node:fs";
import {createHash} from "node:crypto";

import assert from "node:assert/strict";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {ReplayRequest} from "@workbench/replay-request";

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  ready(page: Page): Promise<void>;
  example(page: Page, name: string): Promise<void>;
  run(page: Page, outcome: string): Promise<void>;
}

declare global {
  interface Window {
    ledgerSource?: string;
    exchanged?: boolean;
  }
}

export function registerRelaxationCases({test, expect, ready, example, run}: Hooks) {
  test("single fairness changes distinguish Print Shop guarantees and an incomplete replay",async({page})=>{
    await page.setViewportSize({width:390,height:844});
    await ready(page);
    await example(page,"print-shop");
    await page.locator("#scenario").selectOption("RoutineInspection");
    await page.locator("#property").selectOption("AllOrdersPrinted");
    await run(page,"holds");
    const action=page.getByRole("button",{name:"Test one assumption at a time"});
    const results=page.locator("#relaxation-results");
    await action.click();
    await expect(results).toBeFocused();
    await expect(results).toContainText("checks complete · replay complete");
    await expect(results).toContainText("Drop Warmup · violation · replay verified");
    await expect(results).toContainText("Drop BellHandling · holds in this scope");
    await expect(results).toContainText("Drop LedgerInspection · violation · replay verified");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","holds");
    const ledger=page.getByRole("button",{name:"Show failure · Drop LedgerInspection"});
    await ledger.click();
    const pair=page.locator("#scheduling-pair");
    await expect(pair).toBeFocused();
    await expect(pair).toContainText("orderPoster → finishWarmup → missBell → loop starts → stay in this state → repeat the loop");
    const download=async (name: string)=>{
      const saved=page.waitForEvent("download");
      await pair.getByRole("button",{name}).click();
      const file=await saved;
      return [file.suggestedFilename(),readFileSync(await file.path(),"utf8")] as const;
    };
    const [modelName,source]=await download("Save matching source");
    const [traceName,trace]=await download("Save matching trace");
    const prefix="scheduling-"+createHash("sha256").update(trace).digest("hex").slice(0,12);
    expect(modelName).toBe(prefix+".model");
    expect(traceName).toBe(prefix+".trace.json");
    expect(source).not.toContain("assume LedgerInspection:");
    expect(source).toContain("assume BellHandling:");
    // Read the saved trace independently and replay the original bytes.
    const receipt: unknown = JSON.parse(trace);
    assert(receipt !== null && typeof receipt === "object" && "payload" in receipt);
    const {payload} = receipt;
    assert(payload !== null && typeof payload === "object" && "source_sha256" in payload);
    expect(payload.source_sha256).toBe(createHash("sha256").update(source).digest("hex"));
    const request = {source,trace,work_limit:"5000000"} satisfies Pick<ReplayRequest,"source" | "trace" | "work_limit">;
    const replay = await page.evaluate(async request => {
      const path = "./webmcp.js";
      const tools: unknown = await import(path);
      if (!tools || typeof tools !== "object" || !("executeTool" in tools) || typeof tools.executeTool !== "function") {
        throw Error("Missing packaged replay tool");
      }
      const result: unknown = await tools.executeTool("replay",request);
      if (!result || typeof result !== "object" || !("status" in result)) throw Error("Missing replay status");
      return result.status;
    },request);
    expect(replay).toBe("valid_replay");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","holds");
    await page.locator(".advanced summary").click();
    // Pay for all checks and the first replay, leaving too little work for the last.
    const charges=await results.getByText(/Inspection used/).textContent();
    const match=/Checks used (\d+) and verified replays used (\d+)/.exec(charges ?? "");
    assert(match, "Missing inspection work charges");
    await page.locator("#work-limit").fill(String(Number(match[1])+Number(match[2])-1));
    await expect(results).toHaveCount(0);
    await expect(pair).toHaveCount(0);
    await action.click();
    await expect(results).toContainText("checks complete · replay incomplete");
    await expect(results).toContainText("Drop LedgerInspection · violation · replay incomplete");
    await expect(ledger).toHaveCount(0);
    await page.getByRole("button",{name:"Show failure · Drop Warmup"}).click();
    await expect(pair).toContainText("orderPoster → loop starts");
    await page.locator("#work-limit").fill("0");
    await action.click();
    await expect(results).toContainText("checks incomplete · replay none requested");
    await expect(results).toContainText("Drop Warmup · not started");
    await page.locator("#scenario").selectOption("ReadThrough");
    await expect(results).toHaveCount(0);
  });

  test("single fairness changes reject a trace exchanged between edited models",async({page})=>{
    // Simulate a producer pairing the Warmup trace with the ledger rule
    // in both the initial receipt and the repeated walk.
    await page.addInitScript(`(()=>{
      const descriptor=Object.getOwnPropertyDescriptor(Worker.prototype,"onmessage");
      Object.defineProperty(Worker.prototype,"onmessage",{
        ...descriptor,set(listener){
          if(!listener) return descriptor.set.call(this,listener);
          descriptor.set.call(this,async function(event){
            const message=JSON.parse(event.data);
            const reply=message.type==="result" && JSON.parse(message.response);
            if(reply?.report?.kind==="fairness_relaxation_v1"){
              const report=reply.report;
              const rows=report.relaxation.rows;
              const a=rows[1].assessment,b=rows[3].assessment;
              [a.source_sha256,b.source_sha256]=[b.source_sha256,a.source_sha256];
              if(report.selected_evidence){
                const pair=report.selected_evidence.artifact;
                pair.source=window.ledgerSource;
                window.exchanged=true;
              }
              message.response=JSON.stringify(reply);
              message.presentation_sha256=Array.from(new Uint8Array(await crypto.subtle.digest(
                "SHA-256",new TextEncoder().encode(message.response))),b=>b.toString(16).padStart(2,"0")).join("");
              return listener.call(this,new MessageEvent("message",{data:JSON.stringify(message)}));
            }
            listener.call(this,event);
          });
        }
      });
    })();`);
    await ready(page);
    await example(page,"print-shop");
    await page.locator("#property").selectOption("AllOrdersPrinted");
    await page.evaluate(async()=>{
      const source=await (await fetch("./examples/print-shop/print_shop.model")).text();
      window.ledgerSource=source.replace(/assume LedgerInspection:.*/," ");
    });
    await page.locator("#relax-fairness").click();
    await page.getByRole("button",{name:"Show failure · Drop Warmup"}).click();
    await expect(page.locator("#relaxation-results")).toContainText("did not match this query");
    expect(await page.evaluate(()=>window.exchanged)).toBe(true);
    await expect(page.locator("#scheduling-pair")).toHaveCount(0);
  });

  test("single fairness changes keep a witness and explain an unlabeled baseline",async({page})=>{
    await ready(page);
    await example(page,"fair-lock");
    await run(page,"violation");
    await page.locator("#step-index").fill("3");
    await page.locator("#step-index").press("Tab");
    await page.locator("#relax-fairness").click();
    const results=page.locator("#relaxation-results");
    await expect(results).toContainText("No labeled assumptions");
    await expect(results).toContainText("Unlabeled assumptions left in place: 2");
    await expect(results).toContainText("Baseline · violation · replay verified");
    await page.getByRole("button",{name:"Show failure · Baseline"}).click();
    await expect(page.locator("#scheduling-pair")).toContainText("repeat the loop");
    await expect(page.locator("#step-index")).toHaveValue("3");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
  });

  test("single fairness changes flag vacuity and reject a previous allowance",async({page})=>{
    await page.addInitScript(`(()=>{
      const descriptor=Object.getOwnPropertyDescriptor(Worker.prototype,"onmessage");
      Object.defineProperty(Worker.prototype,"onmessage",{
        ...descriptor,set(listener){
          if(!listener) return descriptor.set.call(this,listener);
          descriptor.set.call(this,function(event){
            const message=JSON.parse(event.data);
            if(message.type==="result" && JSON.parse(message.response).report?.kind==="fairness_relaxation_v1"){
              if(window.previousRelaxation){
                for (const key of ["response","presentation_sha256"]) message[key]=window.previousRelaxation[key];
                return listener.call(this,new MessageEvent("message",{data:JSON.stringify(message)}));
              }
              window.previousRelaxation=message;
            }
            listener.call(this,event);
          });
        }
      });
    })();`);
    await ready(page);
    await page.setViewportSize({width:390,height:844});
    const label="Long".repeat(38);
    const source=`model Delivery {
      var done: Bool
      init { not done }
      action finish() when not done { done := true }
      temporal Progress = always(false implies eventually(done))
      scenario Original { assume ${label}: strong_fair(finish()) }
      check Progress in Original
    }`;
    await page.locator("#source-file").setInputFiles({name:"untriggered.model",mimeType:"text/plain",buffer:Buffer.from(source)});
    await expect(page.locator("#scenario")).toHaveValue("Original");
    const results=page.locator("#relaxation-results");
    const action=page.locator("#relax-fairness");
    await action.evaluate(button=>{
      const property = document.querySelector("#property");
      if (!(button instanceof HTMLElement) || !(property instanceof HTMLElement)) throw Error("Missing fairness controls");
      button.click();
      property.focus();
    });
    await expect(results).toContainText("Weaken "+label+" to weak fairness · holds in this scope · no trigger observed");
    expect(await results.evaluate(list=>list.scrollWidth<=list.clientWidth)).toBe(true);
    await expect(page.locator("#property")).toBeFocused();
    await page.locator(".advanced summary").click();
    await page.locator("#work-limit").fill("1");
    await action.click();
    await expect(results).toContainText("did not match");
    await expect(results).not.toContainText("holds");
  });
}

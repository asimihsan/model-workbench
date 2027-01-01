import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckRequest} from "@workbench/check-request";
import type {StudyBatchRequest} from "@workbench/study-batch-request";

type VerifiedCheck = Extract<CheckRequest, {operation: "check_verified"}>;

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  ready(page: Page): Promise<void>;
  example(page: Page, name: string): Promise<void>;
  advance(page: Page): Promise<void>;
  source(name: string): string;
  openSource(page: Page, source: string): Promise<void>;
  run(page: Page, outcome: string): Promise<void>;
  checkBatch(page: Page, source: string, options: {owned: boolean}): Promise<void>;
}

declare global {
  interface Window {
    groupRequests?: string[];
    dropLast?: boolean;
  }
}

export function registerGroupCases({test, expect, ready, example, advance, source, openSource, run, checkBatch}: Hooks) {
  if (process.env["WORKBENCH_EXPECT_OWNED_SOLVER"] === "0") {
    test("verified solver keeps shared behavioral tools available", async ({playwright,browserName,baseURL}) => {
      test.skip(browserName !== "chromium", "Native WebMCP requires Chromium");
      const browser = await playwright.chromium.launch({args:["--enable-features=WebMCP"]});
      try {
        const page = await browser.newPage(baseURL ? {baseURL} : {});
        await ready(page);
        await expect.poll(() => page.evaluate(async () => {
          const api = (document as Document & {modelContext?: {getTools(): Promise<{name: string}[]>}}).modelContext;
          if (!api) throw Error("Missing WebMCP browser API");
          return (await api.getTools()).some(tool=>tool.name==="model_workbench_check_all");
        })).toBe(true);
        await checkBatch(page,source("rollback"),{owned:false});
      } finally { await browser.close(); }
    });
  }
  async function open(page: Page) {
    await ready(page);
    await example(page, "rollback");
    const panel = page.locator("#group-checks");
    await panel.locator("summary").click();
    return panel;
  }
  test("group of checks rejects an equal-length replacement from another scenario",async({page})=>{
    const otherScenarios: NonNullable<StudyBatchRequest["filters"]>["scenarios"] = ["LeaseOnly"];
    await page.addInitScript(`(()=>{
      const send=Worker.prototype.postMessage;
      let replaced=false;
      Worker.prototype.postMessage=function(packet,...rest){
        if (!replaced && typeof packet==="string"){
          const envelope=JSON.parse(packet);
          const request=JSON.parse(envelope.request);
          if(request.operation==="study_safety_batch"){
            replaced=true;
            request.filters.scenarios=${JSON.stringify(otherScenarios)};
            envelope.request=JSON.stringify(request);
            packet=JSON.stringify(envelope);
          }
        }
        return send.call(this,packet,...rest);
      };
    })();`);
    await ready(page);
    await openSource(page,source("fencing").split("  check NoStaleWrites in Safe")[0]+`
  check NoStaleWrites in Safe
  check Defined in Safe
  check NoStaleWrites in LeaseOnly
  check Defined in LeaseOnly
}`);
    await expect(page.locator("#scenario option[value=LeaseOnly]")).toHaveCount(1);
    const panel=page.locator("#group-checks");
    await panel.locator("summary").click();
    const button=panel.getByText("All declared checks");
    await button.click();
    await expect(page.locator("#transport-status")).toContainText("Invalid or incomplete safety group");
    await expect(panel.locator("li")).toHaveCount(0);
    await button.click();
    await expect(panel.locator("li")).toContainText(["Holds","Holds","Violation found","Holds"]);
  });
  test("group of checks shares Fencing safety, opts out and replays a violation", async({page})=>{
    await page.addInitScript(`(()=>{
      window.groupRequests=[];
      const send=Worker.prototype.postMessage;
      Worker.prototype.postMessage=function(packet,...rest){
        if(typeof packet==="string"){
          const {request}=JSON.parse(packet);
          if(typeof request==="string"){
            const {operation}=JSON.parse(request);
            if(["check_verified","study_safety_batch"].includes(operation))window.groupRequests.push(operation);
          }
        }
        return send.call(this,packet,...rest);
      };
    })();`);
    const takeRequests=()=>page.evaluate(()=>{
      if (!window.groupRequests) throw Error("Missing group request recorder");
      return window.groupRequests.splice(0);
    });
    await ready(page);
    const model = source("fencing").split("  check NoStaleWrites in Safe")[0] + `
  find reachable NewOwnerWrote in Safe expect found
  check NoStaleWrites in Safe expect holds
  check GrantBlocksFirstOldWrite in Safe expect violation
  check Defined in Safe expect holds
  check NoStaleWrites in LeaseOnly expect violation
  check Defined in LeaseOnly expect holds
}`;
    await openSource(page,model);
    await expect(page.locator("#scenario option[value=LeaseOnly]")).toHaveCount(1);
    const panel=page.locator("#group-checks");
    await panel.locator("summary").click();
    const share=panel.getByLabel("Share exploration across compatible safety checks");
    const button=panel.getByText("All declared checks");
    const rows=panel.locator("li");
    const status=page.locator("#transport-status");
    await expect(share).toBeChecked();
    await takeRequests();
    await button.click();
    await expect(rows).toHaveCount(6);
    await expect(status).toContainText("Shared safety groups: 2");
    await expect(rows).toContainText(["Reachable state found","Holds","Violation found","Holds","Violation found","Holds"]);
    expect(await takeRequests()).toEqual(["check_verified","study_safety_batch","study_safety_batch"]);
    const findings=await rows.allTextContents();
    await share.uncheck();
    await button.click();
    await expect(status).toHaveText("Received 6 results. Review each outcome below.");
    await expect(rows).toHaveText(findings);
    expect(await takeRequests()).toEqual(Array(6).fill("check_verified"));
    await share.check();
    await button.click();
    await expect(status).toContainText("Shared safety groups: 2");
    await rows.nth(2).getByRole("button").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
  });
  test("group of checks preserves declaration order, selection and concrete replay", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    const panel = await open(page);
    const rows = panel.locator("li");
    await panel.getByText("All declared checks").click();
    const expected = [
      "fifo · Quiescent — Reachable state found",
      "reorderable · Quiescent — Reachable state found",
      "fifo · ConvergedWhenQuiescent — Holds in this finite scope",
      "reorderable · ConvergedWhenQuiescent — Violation found",
    ] as const;
    await expect(rows).toContainText(expected);
    await panel.getByText("This scenario").click();
    await expect(rows).toHaveCount(2);
    await expect(rows).toContainText([expected[1],expected[3]]);
    await panel.getByText("This property across scenarios").click();
    await expect(rows).toContainText(expected.slice(2));
    await expect(rows.first()).toContainText("Baseline for input changes",{timeout:3000});
    await expect(rows.last()).toContainText("order changed from Fifo to Reorderable");
    await expect(panel.locator(".input-change")).toHaveCount(2);
    expect(await panel.evaluate(el=>el.scrollWidth<=el.clientWidth)).toBe(true);
    await rows.last().getByRole("button").press("Enter");
    await expect(page.locator("#check-evidence")).toBeFocused();
    await expect(page.locator("#check-evidence")).toBeInViewport();
    await expect(rows).toHaveCount(0);
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
  });
  test("group of checks takes its baseline from check order even when scenario order differs", async ({page}) => {
    await ready(page);
    const check = "check ConvergedWhenQuiescent in ";
    const original = source("rollback");
    const reversed = original.replace(
      `${check}fifo\n  ${check}reorderable`,
      `${check}reorderable\n  ${check}fifo`,
    );
    expect(reversed).not.toBe(original);
    await openSource(page, reversed);
    await page.locator("#scenario").selectOption("fifo");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    const panel = page.locator("#group-checks");
    await panel.locator("summary").click();
    await panel.getByText("This property across scenarios").click();
    await expect(panel.locator("li")).toContainText(["reorderable", "fifo"]);
    await expect(panel.locator(".input-change")).toHaveText([
      "Baseline for input changes",
      "order changed from Reorderable to Fifo",
    ]);
  });
  test("group of checks distinguishes a scope change from a chosen witness", async ({page})=>{
    await ready(page);
    await openSource(page,source("rollback")
      .replace("scope Device = {bus}","scope Device = {bus, car}")
      .replace("bind order = Fifo","")
      .replace("bind order = Reorderable","scope Device = {bus} bind order = Reorderable"));
    await page.locator("#scenario").selectOption("reorderable");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    const panel=page.locator("#group-checks");
    await panel.locator("summary").click();
    await panel.getByText("This property across scenarios").click();
    await expect(panel.locator("li")).toContainText(["fifo","reorderable"]);
    await expect(panel.locator(".input-change")).toHaveText([
      "Baseline for input changes",
      "Scope Device changed from {bus, car} to {bus}",
      "order changed from <free> to Reorderable",
    ]);
  });
  test("group of checks reports incomplete searches and clears stale results", async ({page}) => {
    const panel = await open(page);
    await advance(page);
    await page.locator("#solver").selectOption("standard");
    await panel.getByText("All declared checks").click();
    await expect(page.locator("#transport-status")).toContainText("Verification engine",{timeout:2000});
    await page.locator("#solver").selectOption("auto");
    await page.locator("#work-limit").fill("0");
    await panel.getByText("All declared checks").click();
    await expect(panel.locator("li")).toHaveCount(4);
    await expect(panel.locator("li")).toContainText(Array(4).fill("Cutoff"));
    await expect(panel.locator(".input-change")).toHaveCount(0);
    await panel.getByText("This property across scenarios").click();
    await expect(panel.locator("li")).toContainText(["Cutoff","Cutoff"]);
    await expect(panel.locator(".input-change").last()).toContainText("order changed from Fifo to Reorderable");
    await page.locator("#work-limit").fill("5000001");
    await expect(panel.locator("li")).toHaveCount(0);
    await panel.getByText("All declared checks").click();
    await expect(page.locator("#transport-status")).toContainText("at most 5000000");
  });
  test("group of checks explains an empty model without asking for a refresh", async ({page}) => {
    const panel = await open(page);
    await page.locator("#source-file").setInputFiles({
      name:"empty.model", mimeType:"text/plain", buffer:Buffer.from("model Empty {}")
    });
    await expect(page.locator('#scenario option:not([value=""])')).toHaveCount(0);
    await panel.getByText("All declared checks").click();
    await expect(page.locator("#transport-status")).toContainText("Add a check or find declaration");
    await expect(panel.locator("li")).toHaveCount(0);
  });
  for (const interrupt of ["cancel","swap"]) {
    test("group of checks discards partial results on " + interrupt, async ({page}) => {
      const otherScenario: VerifiedCheck["scenario"] = "fifo";
      await page.addInitScript(`((interrupt) => {
        const send = Worker.prototype.postMessage;
        let count = 0;
        Worker.prototype.postMessage = function(packet,...rest) {
          if (typeof packet === "string") {
            const envelope = JSON.parse(packet);
            if (envelope.request?.includes('"check_verified"') && JSON.parse(envelope.request).property === "Quiescent" && ++count === 2) {
              if (interrupt === "cancel") return;
              const request = JSON.parse(envelope.request);
              request.scenario = ${JSON.stringify(otherScenario)};
              envelope.request = JSON.stringify(request);
              packet = JSON.stringify(envelope);
            }
          }
          return send.call(this,packet,...rest);
        };
      })(${JSON.stringify(interrupt)});`);
      const panel = await open(page);
      await page.locator("#run").click();
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
      await page.locator(".step-navigation button").last().click();
      await expect(page.locator("#step-index")).toHaveValue("1");
      await panel.getByText("All declared checks").click();
      const status = page.locator("#transport-status");
      if (interrupt === "cancel") {
        await expect(status).toContainText("Checking 2 of 4");
        await page.locator("#cancel").click();
        await expect(status).toContainText("Cancelled");
      } else {
        await expect(status).toContainText("Invalid group response");
      }
      await expect(panel.locator("li")).toHaveCount(0);
      await expect(page.locator("#stale-result")).toHaveCount(0,{timeout:2000});
      await expect(page.locator("#step-index")).toHaveValue("1");
      await page.locator("#replay").click();
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
      await panel.getByText("All declared checks").click();
      await expect(panel.locator("li")).toHaveCount(4);
    });
  }
  test("group of checks refuses a declaration list missing the only violation", async ({page}) => {
    await page.addInitScript(`(()=>{
      const Original = window.Worker;
      window.Worker = class extends Original {
        constructor(...args) {
          super(...args);
          this.addEventListener("message", event => {
            if (!window.dropLast || typeof event.data !== "string") return;
            const envelope = JSON.parse(event.data);
            if (!envelope.response) return;
            const response = JSON.parse(envelope.response);
            if (response.report?.kind !== "description") return;
            response.report.description.queries.pop();
            window.dropLast = false;
            event.stopImmediatePropagation();
            envelope.response = JSON.stringify(response);
            this.dispatchEvent(new MessageEvent("message",{data:JSON.stringify(envelope)}));
          });
        }
      };
    })();`);
    const panel = await open(page);
    await panel.getByText("All declared checks").click();
    await expect(panel.locator("li")).toHaveCount(4);
    await page.evaluate(() => {window.dropLast = true;});
    await page.getByRole("button",{name:"Refresh choices",exact:true}).click();
    await expect.poll(() => page.evaluate(() => window.dropLast)).toBe(false);
    await expect(panel.locator("li")).toHaveCount(0,{timeout:2000});
    await panel.getByText("All declared checks").click();
    await expect(page.locator("#transport-status")).toContainText("Refresh choices");
    await expect(panel.locator("li")).toHaveCount(0);
  });
  test("declared expectations distinguish a broken control from a regression", async ({page}) => {
    await ready(page);
    await openSource(page, source("rollback")
      .replace("find reachable Quiescent in fifo", "find reachable Quiescent in fifo expect found")
      .replace("check ConvergedWhenQuiescent in fifo", "check ConvergedWhenQuiescent in fifo expect violation")
      .replace("check ConvergedWhenQuiescent in reorderable", "check ConvergedWhenQuiescent in reorderable expect violation"));
    const panel = page.locator("#group-checks");
    await panel.locator("summary").click();
    await panel.getByText("All declared checks").click();
    const rows = panel.locator("li");
    await expect(rows).toContainText([
      "Reachable state found · Expected found · met",
      "reorderable · Quiescent — Reachable state found",
      "Holds in this finite scope · Expected violation · unmet",
      "Violation found · Expected violation · met",
    ]);
    await expect(rows.nth(1)).not.toContainText("Expected");
    await rows.last().getByRole("button").click();
    const note = page.locator("#query-expectation");
    await expect(note).toHaveText("Expected violation · met");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
    await expect(note).toHaveCount(0);
    await page.locator("#scenario").selectOption("fifo");
    await run(page,"holds");
    await expect(note).toHaveText("Expected violation · unmet");
    await advance(page);
    await page.locator("#work-limit").fill("0");
    await expect(note).toHaveCount(0);
    await run(page,"cutoff");
    await expect(note).toHaveText("Expected violation · unresolved");
  });
}

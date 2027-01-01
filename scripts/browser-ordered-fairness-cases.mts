import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {DescribeReply} from "@workbench/describe-reply";
import type {FairnessInspectionReply} from "@workbench/fairness-inspection-reply";
import type {FairnessComparisonReply} from "@workbench/fairness-comparison-reply";

export interface FairnessHooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  ready(page: Page, route?: string): Promise<void>;
  example(page: Page, name: string): Promise<void>;
  run(page: Page, outcome: string): Promise<void>;
}

const descriptionKind = "description" satisfies Extract<DescribeReply, {ok: true}>["report"]["kind"];
const assumptionsKind = "fairness_assumptions_v1" satisfies Extract<FairnessInspectionReply, {ok: true}>["report"]["kind"];
const comparisonKind = "fairness_comparison_v1" satisfies Extract<FairnessComparisonReply, {ok: true}>["report"]["kind"];

declare global {
  interface Window {
    dropGroups?: boolean;
    finishInspection?: () => void;
    swapComparison?: boolean;
  }
}

export function registerOrderedFairnessCases({test, expect, ready, example, run}: FairnessHooks) {
  test("ordered fairness discards results and ranks when refreshed choices lose their group", async ({page}) => {
    await page.addInitScript(`(() => {
      const descriptor = Object.getOwnPropertyDescriptor(Worker.prototype,"onmessage");
      Object.defineProperty(Worker.prototype,"onmessage",{
        ...descriptor,
        set(listener) {
          if (!listener) return descriptor.set.call(this,listener);
          descriptor.set.call(this,function(event) {
            const message=JSON.parse(event.data);
            if (window.dropGroups && message.type==="result" && JSON.parse(message.response).report?.kind==="${descriptionKind}") {
              window.dropGroups=false;
              delete message.presentation_sha256;
              return listener.call(this,new MessageEvent("message",{data:JSON.stringify(message)}));
            }
            listener.call(this,event);
          });
        }
      });
    })();`);
    await ready(page);
    await example(page,"fair-lock");
    const begin=page.getByRole("button",{name:"Order settings to find minima"});
    const refresh=page.getByRole("button",{name:"Refresh choices",exact:true});
    await begin.click();
    await page.getByLabel("Weak rank").fill("0");
    await page.getByLabel("Strong rank").fill("1");
    await page.locator("#compare-progress").click();
    const results=page.locator("#progress-comparison");
    await expect(results).toContainText("minimal among listed settings");
    await page.evaluate(()=>{window.dropGroups=true;});
    await refresh.click();
    await expect(page.locator("#progress-order")).toHaveCount(0);
    await expect(results).toHaveCount(0,{timeout:2500});
    await refresh.click();
    await expect(begin).toBeEnabled();
    await begin.evaluate(button=>{
      (button as HTMLButtonElement).click();
      document.querySelector<HTMLSelectElement>("#property")!.focus();
    });
    await expect(page.getByLabel("Weak rank")).toHaveValue("");
    await page.evaluate(()=>new Promise<number>(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
    await expect(page.locator("#property")).toBeFocused();
  });

  test("ordered fairness compares explicit ranks without replacing the phone witness", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page);
    await example(page,"fair-lock");
    await run(page,"violation");
    const order=page.locator("#progress-order");
    const report=page.locator("#progress-comparison");
    const compare=page.locator("#compare-progress");
    await order.getByRole("button",{name:"Order settings to find minima"}).click();
    await expect(page.locator("#order-instructions")).toBeFocused();
    await expect(page.getByLabel("Weak rank")).toBeInViewport();
    await expect(compare).toBeDisabled();
    const axis=order.getByRole("group",{name:"Axis 1"});
    const weak=axis.getByLabel("Weak rank");
    const strong=axis.getByLabel("Strong rank");
    await expect(weak).toHaveValue("");
    await axis.getByLabel("Axis name").pressSequentially("Acquisition");
    await weak.fill("0");
    await strong.fill("256");
    await expect(compare).toBeDisabled();
    await strong.fill("00");
    await expect(order).toContainText("repeats an earlier setting");
    await strong.fill("1");
    await compare.click();
    await expect(report).toContainText("Strong · holds in this scope · minimal among listed settings · Acquisition = 1");
    await expect(report).toContainText("Weak · violation · replay verified · not sufficient");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await order.getByRole("button",{name:"Add axis"}).click();
    await expect(report).toHaveCount(0);
    await expect(compare).toBeDisabled();
    const second=order.getByRole("group",{name:"Axis 2"});
    await second.getByLabel("Weak rank").fill("1");
    await second.getByLabel("Strong rank").fill("0");
    await compare.click();
    await expect(report).toContainText("Acquisition = 1, Axis 2 = 0");
    expect(await order.evaluate(el=>el.scrollWidth<=el.clientWidth)).toBe(true);
    await page.locator(".advanced summary").click();
    await page.locator("#work-limit").fill("0");
    await expect(report).toHaveCount(0);
    await expect(strong).toHaveValue("1");
    await compare.click();
    await expect(report).toContainText("not started · sufficiency unknown");
    await expect(report).not.toContainText("minimal among listed settings");
    await order.getByRole("button",{name:"Clear ordering"}).click();
    await expect(report).toHaveCount(0);
    await expect(compare).toBeEnabled();
    await order.getByRole("button",{name:"Order settings to find minima"}).click();
    await page.locator("#scenario").selectOption("Strong");
    await expect(axis).toHaveCount(0);
  });

  test("ordered fairness cannot cancel a running inspection or steal focus", async ({page}) => {
    await page.addInitScript(`(() => {
      const descriptor = Object.getOwnPropertyDescriptor(Worker.prototype, "onmessage");
      Object.defineProperty(Worker.prototype, "onmessage", {
        ...descriptor,
        set(listener) {
          if (!listener) return descriptor.set.call(this, listener);
          descriptor.set.call(this, function(event) {
            const message = JSON.parse(event.data);
            if (message.type === "result" && JSON.parse(message.response).report?.kind === "${assumptionsKind}") {
              window.finishInspection = () => listener.call(this, event);
            } else listener.call(this, event);
          });
        }
      });
    })();`);
    await ready(page);
    await example(page,"fair-lock");
    await page.locator("#compare-progress").click();
    const select = page.getByRole("button",{name:"Select Weak in Query"});
    await expect(select).toBeEnabled();
    await page.locator("#relax-fairness").click();
    const failure=page.getByRole("button",{name:"Show failure · Baseline"});
    await expect(failure).toBeEnabled();
    await page.getByRole("button",{name:"Inspect fairness assumptions"}).click();
    await page.waitForFunction(() => window.finishInspection !== undefined);
    await expect(select).toBeDisabled({timeout:2000});
    await expect(failure).toBeDisabled({timeout:2000});
    await page.evaluate(() => window.finishInspection!());
    await expect(page.locator("#assumption-report")).toContainText("4 distinct obligations");
    await expect(select).toBeEnabled();
    await expect(failure).toBeEnabled();
    await select.evaluate(button => {
      (button as HTMLButtonElement).click();
      document.querySelector<HTMLSelectElement>("#property")!.focus();
    });
    await page.evaluate(() => new Promise<number>(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    await expect(page.locator("#property")).toBeFocused();
  });

  test("ordered fairness routes a fresh phone investigation to the violating scenario", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page);
    await example(page,"fair-lock");
    await page.locator("#scenario").selectOption("Strong");
    await page.locator("#property").selectOption("NoStarvation");
    await page.locator("#compare-heading").click();
    await page.locator('#compare-panel a[href="#progress-heading"]').click();
    await expect(page.locator("#progress-heading")).toBeInViewport();
    await page.locator("#compare-progress").click();
    const report = page.locator("#progress-comparison");
    await expect(report).toBeFocused();
    await expect(report).toContainText("A guarantee can still hold");
    await expect(report.getByText(/Strong · holds in this scope/)).toBeInViewport();
    await report.getByRole("button",{name:"Select Weak in Query"}).click();
    await expect(page.locator("#run")).toBeFocused();
    await expect(page.locator("#scenario")).toHaveValue("Weak");
    await expect(page.locator("#property")).toHaveValue("NoStarvation");
    await expect(page.locator("#verdict")).toHaveCount(0);
    await run(page,"violation");
    await page.getByRole("button",{name:"View witness",exact:true}).click();
    await expect(page.locator("#witness-heading")).toBeInViewport();
  });

  test("ordered fairness preserves the witness and rejects a genuine reply from another budget", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await page.addInitScript(`(() => {
      const descriptor = Object.getOwnPropertyDescriptor(Worker.prototype, "onmessage");
      Object.defineProperty(Worker.prototype, "onmessage", {
        ...descriptor,
        set(listener) {
          if (!listener) return descriptor.set.call(this, listener);
          descriptor.set.call(this, function(event) {
            const message = JSON.parse(event.data);
            if (message.type === "result" && JSON.parse(message.response).report?.kind === "${comparisonKind}") {
              if (window.swapComparison) {
                window.swapComparison = false;
                for (const key of ["response","presentation_sha256"]) message[key] = window.previousComparison[key];
                return listener.call(this, new MessageEvent("message",{data:JSON.stringify(message)}));
              }
              window.previousComparison = message;
            }
            listener.call(this, event);
          });
        }
      });
    })();`);
    await ready(page);
    await example(page,"fair-lock");
    await run(page,"violation");
    const compare = page.getByRole("button",{name:"Check progress across scenarios",exact:true});
    const report = page.locator("#progress-comparison");
    await expect(page.locator("#progress-scope")).toContainText("Weak, Strong");
    await page.locator("#step-index").fill("3");
    await page.locator("#step-index").press("Tab");
    await compare.click();
    await expect(report).toContainText("Weak · violation · replay verified");
    await expect(report).toContainText("Strong · holds");
    await expect(report).toBeFocused();
    await expect(report.getByText(/Strong · holds in this scope/)).toBeInViewport();
    await report.getByRole("link",{name:"View open witness for Weak"}).click();
    await expect(page.locator("#witness-heading")).toBeInViewport();
    await expect(page.locator("#step-index")).toHaveValue("3");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await page.locator(".advanced summary").click();
    // Structural key syntax must not prevent a temporal comparison.
    await page.locator("#canonical-keys").fill("a,");
    await compare.click();
    await expect(report).toContainText("Weak · violation · replay verified");
    await page.locator("#work-limit").fill("0");
    await expect(report).toHaveCount(0);
    await page.evaluate(() => { window.swapComparison = true; });
    await compare.click();
    await expect(report).toContainText("did not match");
    await compare.click();
    await expect(report).toContainText("Checks incomplete");
    await expect(report).toContainText("Strong · not started");
    await expect(report).not.toContainText("holds");
  });
}

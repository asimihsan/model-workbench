// A comparison owns its baseline trace. Its original check can be absent.
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  ready(page: Page, route?: string): Promise<void>;
  alterComparison(page: Page, change: string, workerSetup?: string): Promise<void>;
}

declare global {
  interface Window {
    messagesSent: number;
  }
}

export function registerComparisonSource({test,expect,ready,alterComparison}: Hooks) {
  async function compare(page: Page) {
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/?example=fencing");
    await page.locator("#scenario").selectOption("VolatileFence");
    await page.locator("#property").selectOption("NoStaleWrites");
    await page.locator("#compare-heading").click();
    await page.locator("#contrast-alternative").selectOption("Safe");
    await page.locator("#run-contrast").click();
  }
  async function open(page: Page) {
    await compare(page);
    await page.getByRole("button",{name:"First difference",exact:true}).click();
  }
  test("comparison source links return to the exact Fencing difference without a check",async({page})=>{
    await page.addInitScript(`(() => {
      window.messagesSent=0;
      const send=Worker.prototype.postMessage;
      Worker.prototype.postMessage=function(...args){window.messagesSent++;return send.apply(this,args)};
    })();`);
    await open(page);
    await expect(page.locator("#contrast-incoming-call")).toHaveText("restart()");
    const links=page.locator("#comparison-source");
    const original=await page.evaluate(()=>window.messagesSent);
    await links.getByRole("button",{name:"Inspect baseline guard for restart"}).click({timeout:3500});
    await expect.poll(()=>page.evaluate(()=>window.getSelection()!.toString())).toBe("not restarted");
    await page.keyboard.press("Alt+Enter");
    await expect(page.locator("#contrast-state-detail")).toBeFocused();
    await links.getByRole("button",{name:"Inspect assignment to stored"}).click({timeout:3500});
    await expect.poll(()=>page.evaluate(()=>window.getSelection()!.toString()))
      .toBe("stored := if policy == VolatileFence then Zero else stored");
    await page.getByRole("button",{name:"Back to comparison state 5"}).click();
    await expect(page.locator("#contrast-state-detail")).toBeFocused();
    await expect(page.locator("#contrast-position")).toHaveText("State 5 of 6");
    expect(await page.evaluate(()=>window.messagesSent)).toBe(original);
    await page.locator("#contrast-next-state").click();
    await expect(page.locator("#contrast-incoming-call")).toContainText("deliver");
    await links.getByRole("button",{name:"Inspect assignment to stored"}).click();
    await expect.poll(()=>page.evaluate(()=>window.getSelection()!.toString()))
      .toBe("stored := if accepts(c) then token(c) else stored");
    await page.keyboard.insertText("true");
    await expect(links).toHaveCount(0);
    await expect(page.getByRole("button",{name:"Back to comparison state 6"})).toHaveCount(0);
  });
  test("comparison source rejects a different incoming action on the same baseline",async({page})=>{
    await alterComparison(page,`
      if (packet.report?.selected_state?.incoming_call?.action==="restart") {
        packet.report.selected_state.incoming_call.action="fence";
      }
    `);
    await open(page);
    await expect(page.locator("#transport-status")).toContainText("comparison did not match",{timeout:3500});
    await expect(page.locator("#contrast-incoming-call, #comparison-source")).toHaveCount(0);
  });
  test("comparison source rejects a substituted first difference before navigation",async({page})=>{
    await alterComparison(page,`
      if (!Object.hasOwn(input,"state")) {
        if (packet.report.assessment.path.first_different_state !== 5) throw Error("Unexpected Fencing control");
        packet.report.assessment.path.first_different_state = 4;
      }
    `);
    await compare(page);
    await expect(page.locator("#transport-status")).toContainText("comparison did not match",{timeout:3500});
    await expect(page.locator("#contrast-result, #comparison-source")).toHaveCount(0);
  });
  test("Fencing tutorial follows the reset through comparison and back to the stale write",async({page})=>{
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/?example=fencing");
    await page.locator("#scenario").selectOption("VolatileFence");
    await page.locator("#property").selectOption("NoStaleWrites");
    await page.locator("#run").click();
    await page.locator("#replay-witness").click();
    await expect(page.locator(".replay-diagram")).toContainText("Replay verified");
    const next=page.getByRole("button",{name:"Next",exact:true});
    for(let i=0;i<5;i++) await next.click();
    await expect(page.locator("#selected-step")).toHaveText("5. restart()");
    const full = page.locator(".witness details").filter({hasText:"Full state"}).first();
    await full.locator("summary").first().click();
    const value = (name: string) => full.locator("dt").filter({hasText:new RegExp("^"+name+"$")}).locator("+ dd");
    await expect(value("stored")).toHaveText("Zero");
    await expect(value("acknowledged")).toHaveText("Two");
    await page.getByRole("button",{name:"Show assignment to stored"}).click();
    await page.keyboard.press("Alt+Enter");
    await expect(page.locator("#selected-step")).toBeFocused();
    await page.locator("#compare-heading").click();
    await page.locator("#contrast-alternative").selectOption("Safe");
    await page.locator("#compare-variables").getByRole("button",{name:"stored",exact:true}).click();
    await page.locator("#run-contrast").click();
    const result = page.getByRole("button",{name:"View comparison",exact:true});
    await expect(result).toBeInViewport({timeout:4000});
    await result.click();
    await expect(page.locator("#check-evidence")).toBeFocused();
    await page.getByRole("button",{name:"First difference",exact:true}).click();
    await page.getByRole("button",{name:"Inspect assignment to stored"}).click();
    await page.getByRole("button",{name:"Back to comparison state 5"}).click();
    const row=page.locator("#contrast-state-detail tbody tr").filter({hasText:"stored"});
    await expect(row.locator("td")).toHaveText(["Zero","Two"]);
    await page.locator("#return-witness").click();
    await expect(page.locator("#selected-step")).toHaveText("5. restart()");
    await next.click();
    await expect(page.locator("#selected-step")).toHaveText("6. deliver(c=Alice)");
    // Measure before Playwright can scroll to any lower control.
    const changes = page.locator("#witness-changes");
    const stale = changes.locator("dt").filter({hasText:"stale"}).locator("+ dd");
    await expect(stale).toHaveText("false → true");
    await expect(stale).toBeInViewport({ratio:1,timeout:2500});
    await full.locator("summary").first().click();
    await expect(value("applied")).toHaveText("One");
    await expect(value("stale")).toHaveText("true");
    await expect(value("acknowledged")).toHaveText("Two");
  });
}

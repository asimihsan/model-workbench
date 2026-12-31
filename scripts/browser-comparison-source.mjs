// A comparison owns its baseline trace. Its original check can be absent.
export function registerComparisonSource({test,expect,ready,alterComparison}) {
  async function compare(page) {
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/?example=fencing");
    await page.locator("#scenario").selectOption("VolatileFence");
    await page.locator("#property").selectOption("NoStaleWrites");
    await page.locator("#compare-heading").click();
    await page.locator("#contrast-alternative").selectOption("Safe");
    await page.locator("#run-contrast").click();
  }
  async function open(page) {
    await compare(page);
    await page.getByRole("button",{name:"First difference",exact:true}).click();
  }
  test("comparison source links return to the exact Fencing difference without a check",async({page})=>{
    await page.addInitScript(()=>{
      window.messagesSent=0;
      const send=Worker.prototype.postMessage;
      Worker.prototype.postMessage=function(...args){window.messagesSent++;return send.apply(this,args)};
    });
    await open(page);
    await expect(page.locator("#contrast-incoming-call")).toHaveText("restart()");
    const links=page.locator("#comparison-source");
    const original=await page.evaluate(()=>window.messagesSent);
    await links.getByRole("button",{name:"Inspect assignment to stored"}).click({timeout:3500});
    await expect.poll(()=>page.evaluate(()=>window.getSelection().toString()))
      .toBe("stored := if policy == VolatileFence then Zero else stored");
    await page.getByRole("button",{name:"Back to comparison state 5"}).click();
    await expect(page.locator("#contrast-state-detail")).toBeFocused();
    await expect(page.locator("#contrast-position")).toHaveText("State 5 of 6");
    expect(await page.evaluate(()=>window.messagesSent)).toBe(original);
    await page.locator("#contrast-next-state").click();
    await expect(page.locator("#contrast-incoming-call")).toContainText("deliver");
    await links.getByRole("button",{name:"Inspect assignment to stored"}).click();
    await expect.poll(()=>page.evaluate(()=>window.getSelection().toString()))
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
}

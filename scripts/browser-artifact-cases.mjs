export function registerArtifactCases({test, expect, ready, run}) {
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
        const {executeTool}=await import("./webmcp.js");
        const source=await (await fetch("./examples/fair-lock/fair_lock.model")).text();
        const work_limit="5000000";
        const checked=await executeTool("check_verified",{source,scenario:"Weak",property:"NoStarvation",solver:"auto",work_limit});
        return executeTool(operation,{source,trace:checked.report.trace,work_limit});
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
      JSON.parse = function(text,...args) {
        if (typeof text === "string" && text.includes('"witness"')) window.traceParses++;
        return parse.call(this,text,...args);
      };
      const pause = new Promise(resolve => { window.releaseDigest = resolve; });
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
    await page.evaluate(() => window.releaseDigest());
    const panel = page.locator(".replay-diagram");
    await expect(panel).toHaveText("Diagram cancelled.");
    await draw.click();
    await expect(panel).toContainText("Replayed 4 steps");
    await expect(panel.locator("iframe")).toHaveCount(1);
    expect(await page.evaluate(() => window.traceParses)).toBe(0);
  });
}

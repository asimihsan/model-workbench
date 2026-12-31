import {toolNames} from "../crates/web/public/webmcp.js";

// Delay UI initialization until the independent checking Worker has answered.
export async function checkColdReduction(browser,origin,source) {
  const page=await browser.newPage();
  const gate=Promise.withResolvers();
  try {
    await page.route("**/pkg/ui_bg.wasm",async route=>{
      await gate.promise;
      await route.continue();
    });
    await page.addInitScript(()=>{
      const Worker=window.Worker;
      window.Worker=class extends Worker {
        constructor(url,options){
          super(url,options);
          if(String(url).endsWith("/tool-worker.js")) this.addEventListener("message",event=>{
            if(event.data.raw) window.receivedReduction=true;
          });
        }
      };
    });
    await page.goto(origin+"/nested/site/workbench/",{waitUntil:"commit"});
    await page.evaluate(async ({source,expected})=>{
      const api=document.modelContext;
      let tool;
      for(let i=0;i<200;i++) {
        const tools=await api.getTools();
        if(tools.length===expected) {
          tool=tools.find(t=>t.name==="model_workbench_check_reduced_safety");
          if(tool) break;
        }
        await new Promise(resolve=>setTimeout(resolve,25));
      }
      if (!tool) throw Error("Cold check missing");
      window.pendingReduction=api.executeTool(tool,{source,scenario:"fifo",
        property:"ConvergedWhenQuiescent",work_limit:"5000000"});
    },{source,expected:toolNames.length});
    await page.waitForFunction(()=>window.receivedReduction,null,{timeout:10000});
    gate.resolve();
    const answer=await page.evaluate(()=>window.pendingReduction);
    if ((typeof answer==="string" ? JSON.parse(answer) : answer).status!=="holds")
      throw Error("Cold reduced check failed: "+JSON.stringify(answer).slice(0,100));
    await page.locator(".cm-content").waitFor({state:"visible"});
    if(await page.locator(".cm-content").count()!==1) throw Error("UI mounted twice");
  } finally {
    gate.resolve();
    await page.close();
  }
}

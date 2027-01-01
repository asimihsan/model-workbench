import type {Browser} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckReducedSafetyToolArguments} from "@workbench/check-reduced-safety-tool-arguments";

declare global {
  interface Window {
    receivedReduction?: boolean;
    pendingReduction?: Promise<unknown>;
  }
}

// Delay UI initialization until the independent checking Worker has answered.
export async function checkColdReduction(browser: Browser, origin: string, source: string, expectedToolCount: number) {
  const page=await browser.newPage();
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  try {
    await page.route("**/pkg/ui_bg.wasm",async route=>{
      await gate;
      await route.continue();
    });
    await page.addInitScript(()=>{
      const Worker=window.Worker;
      window.Worker=class extends Worker {
        constructor(url: string | URL, options?: WorkerOptions){
          super(url,options);
          if(String(url).endsWith("/tool-worker.js")) this.addEventListener("message",({data}: MessageEvent<unknown>)=>{
            if(data && typeof data === "object" && "raw" in data && data.raw) window.receivedReduction=true;
          });
        }
      };
    });
    await page.goto(origin+"/nested/site/workbench/",{waitUntil:"commit"});
    await page.evaluate(async ({source,expected})=>{
      const api=document.modelContext;
      if (!api) throw Error("Missing WebMCP browser API");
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
      const request = {source,scenario:"fifo",property:"ConvergedWhenQuiescent",work_limit:"5000000"} satisfies
        CheckReducedSafetyToolArguments;
      window.pendingReduction=api.executeTool(tool,request);
    },{source,expected:expectedToolCount});
    await page.waitForFunction(()=>window.receivedReduction,null,{timeout:10000});
    release();
    const answer=await page.evaluate(()=>window.pendingReduction);
    const result: unknown = typeof answer==="string" ? JSON.parse(answer) : answer;
    if (!result || typeof result !== "object" || !("status" in result) || result.status!=="holds")
      throw Error("Cold reduced check failed: "+String(JSON.stringify(answer)).slice(0,100));
    await page.locator(".cm-content").waitFor({state:"visible"});
    if(await page.locator(".cm-content").count()!==1) throw Error("UI mounted twice");
  } finally {
    release();
    await page.close();
  }
}

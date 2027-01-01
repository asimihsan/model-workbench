import fs from "node:fs";
import {browserBenchmarkIdentity} from "./browser_benchmark_identity.mts";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckRequest} from "@workbench/check-request";
import type {WorkerRequest} from "@workbench/worker-request";
import type {WorkerResponse} from "@workbench/worker-response";

type OrdinaryCheck = Extract<CheckRequest, {operation: "check"}>;
type Query = Pick<OrdinaryCheck,"source" | "scenario" | "property"> & {id: string};

// The packaged Worker emits this envelope. Keep its decoding inside the
// original timing boundary and check the measured outcomes separately.
type Envelope = WorkerResponse & {id?: string};

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  ready(page: Page): Promise<void>;
  source(name: string): string;
}

interface PreparedCheckReply {
  ok: boolean;
  report: {outcome: string; stats: {states: string; named_edges: string}};
}

export function registerWorkerBenchmarkCases({test, expect, ready, source}: Hooks) {
  test("prepared Worker measurements separate repeated source from fresh source", async ({page},testInfo) => {
    await ready(page);
    const model=source("fair-lock").replaceAll("scope Client = {alice, bob}","scope Client = exactly 6");
    const receipt=await page.evaluate(async (source)=>{
      const worker=new Worker("./pkg/engine-worker.js",{type:"module"});
      let sequence=0;
      const check=(text: string)=>new Promise<PreparedCheckReply>((resolve,reject)=>{
        const id=String(++sequence);
        const timer=setTimeout(()=>reject(new Error("Worker measurement timeout")),30_000);
        worker.onmessage=(event: MessageEvent<string>)=>{
          const message: Envelope=JSON.parse(event.data);
          if(message.id!==id)return;
          if(message.type==="result"){clearTimeout(timer);resolve(JSON.parse(message.response));}
          else if(message.type==="error"){clearTimeout(timer);reject(new Error(message.message));}
        };
        worker.onerror=(event)=>{clearTimeout(timer);reject(new Error(event.message));};
        const request={operation:"check",source:text,scenario:"Strong",property:"MutualExclusion"} satisfies OrdinaryCheck;
        const envelope={id,revision:id,request:JSON.stringify(request)} satisfies WorkerRequest;
        worker.postMessage(JSON.stringify(envelope));
      });
      try {
        await check(source); // Exclude WASM startup and first document preparation.
        const rows=[];
        for(const mode of ["cached","fresh"]){
          const elapsed=[];
          for(let i=0;i<30;i++){
            const text=mode==="cached"?source:source+`\n// Measurement identity ${i}\n`;
            const before=performance.now();
            const response=await check(text);
            elapsed.push(performance.now()-before);
            if(!response.ok||response.report.outcome!=="holds"||response.report.stats.states!=="256"||response.report.stats.named_edges!=="1056")throw new Error(JSON.stringify(response));
          }
          const sorted=[...elapsed].sort((a,b)=>a-b);
          const low=sorted[14],high=sorted[15];
          if (low===undefined || high===undefined) throw Error("Incomplete Worker samples");
          rows.push({mode,samples_ms:elapsed,median_ms:(low+high)/2});
        }
        return {measurement:"real_worker_roundtrip_ms",includes:"transport, JSON, WASM checking; fresh mode reparses unique comment identities",excludes:"initial WASM startup",states:"256",named_edges:"1056",rows};
      }finally{worker.terminate();}
    },model);
    const filename=testInfo.outputPath("prepared-worker.json");
    fs.writeFileSync(filename,JSON.stringify(receipt,null,2));
    await testInfo.attach("prepared-worker",{path:filename,contentType:"application/json"});
    expect(receipt.rows).toHaveLength(2);
  });

  test("dense storage Worker queries compare frozen baseline in interleaved groups", async ({page,browser},testInfo) => {
    test.skip(!process.env["WORKBENCH_BASELINE_DIST"],"requires independently built frozen baseline");
    test.setTimeout(300_000);
    await ready(page);
    const identity=await browserBenchmarkIdentity(page,browser);
    const queries: Query[]=[
      {id:"lock6",source:source("fair-lock").replaceAll("scope Client = {alice, bob}","scope Client = exactly 6"),scenario:"Strong",property:"MutualExclusion"},
      {id:"two-phase-commit4",source:source("two-phase-commit").replaceAll("scope RM = exactly 2","scope RM = exactly 4"),scenario:"Safe",property:"Consistent"},
      {id:"two-phase-commit3",source:source("two-phase-commit").replaceAll("scope RM = exactly 2","scope RM = exactly 3"),scenario:"Safe",property:"Consistent"},
    ];
    const receipt=await page.evaluate(async (queries)=>{
      const variants=["baseline","candidate"] as const;
      const workers=[
        new Worker("/baseline/pkg/engine-worker.js",{type:"module"}),
        new Worker("/pkg/engine-worker.js",{type:"module"}),
      ] as const;
      let sequence=0;
      const check=(worker: Worker,query: Query)=>new Promise<string>((resolve,reject)=>{
        const id=String(++sequence);
        const timer=setTimeout(()=>reject(new Error("benchmark Worker timeout")),30_000);
        worker.onmessage=(event: MessageEvent<string>)=>{
          const result: Envelope=JSON.parse(event.data);
          if(result.id!==id)return;
          if(result.type==="error"){clearTimeout(timer);reject(new Error(result.message));}
          else if(result.type==="result"){clearTimeout(timer);resolve(result.response);}
        };
        worker.onerror=(event)=>{clearTimeout(timer);reject(new Error(event.message));};
        const request={operation:"check",source:query.source,scenario:query.scenario,property:query.property} satisfies OrdinaryCheck;
        const envelope={id,revision:id,request:JSON.stringify(request)} satisfies WorkerRequest;
        worker.postMessage(JSON.stringify(envelope));
      });
      // Serial round trips retain the real Worker path while amortizing the
      // millisecond timer resolution exposed by some browser engines.
      const batchSize=25;
      const rows=[];
      try {
        for(const query of queries){
          const expected=await check(workers[0],query);
          const report: PreparedCheckReply=JSON.parse(expected);
          if(!report.ok||report.report.outcome!=="holds")throw new Error(`benchmark query failed: ${query.id}: ${expected}`);
          if(await check(workers[1],query)!==expected)throw new Error(`baseline parity: ${query.id}`);
          for(let group=0;group<3;group++){
            const samples: [number[],number[]]=[[],[]];
            const batches: [number[],number[]]=[[],[]];
            for(let repetition=0;repetition<10;repetition++){
              const order=(group+repetition)%2?([1,0] as const):([0,1] as const);
              for(const variant of order){
                const start=performance.now();
                for(let item=0;item<batchSize;item++){
                  const actual=await check(workers[variant],query);
                  if(actual!==expected)throw new Error(`response parity: ${query.id}`);
                }
                const elapsed=performance.now()-start;
                batches[variant].push(elapsed);
                samples[variant].push(elapsed/batchSize);
              }
            }
            for(const variant of [0,1] as const)rows.push({query:query.id,group,variant:variants[variant],samples_ms:samples[variant],batch_elapsed_ms:batches[variant]});
          }
        }
        return {measurement:"actual_production_worker_roundtrip_ms",batch_size:batchSize,includes:"transport, JSON, WASM checking with prepared source, response parity comparison",excludes:"first WASM startup and preparation; native heap/RSS",rows};
      } finally {workers.forEach((worker)=>worker.terminate());}
    },queries);
    expect(await browserBenchmarkIdentity(page,browser)).toEqual(identity);
    const filename=testInfo.outputPath("dense-storage-worker.json");
    fs.writeFileSync(filename,JSON.stringify({...receipt,identity},null,2));
    await testInfo.attach("dense-storage-worker",{path:filename,contentType:"application/json"});
    expect(receipt.rows).toHaveLength(18);
  });
}

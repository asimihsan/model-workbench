import assert from "node:assert/strict";
import test from "node:test";
import { install } from "../crates/web/public/webmcp.js";

test("registration and page lifetime own every agent worker", async () => {
  const workers = [];
  globalThis.window = new EventTarget();
  globalThis.Worker = class {
    constructor() { workers.push(this); }
    postMessage(input) { this.input = input; }
    terminate() { this.stopped = true; }
  };
  const request = {source:"model Test {}"};
  let stale, early, attempts = 0;
  await install({async registerTool(tool) {
    attempts++;
    if (stale) throw Error("Unavailable");
    stale = tool;
    early = (await stale.execute(request)).status;
  }});
  assert.equal(attempts,2);
  assert.equal(early,"unavailable");
  assert.equal((await stale.execute(request)).status,"unavailable");
  assert.equal(workers.length,0);
  globalThis.window = new EventTarget();
  let restored;
  const tools = [];
  await install({registerTool: tool => tools.push(tool), waitForToolsUntil: ready => {restored = ready;}});
  const [describe,check,contrast,replay,diagram,coverage,pendingCoverage,verified] = tools;
  assert.deepEqual(tools.map(tool=>tool.name),["describe","check","contrast","replay","replay_diagram","invariant_coverage","pending_coverage","check_verified"].map(n=>"model_workbench_"+n));
  const query = {...request,scenario:"A",property:"B",work_limit:"0",solver:"auto"};
  assert.equal(verified.name,"model_workbench_check_verified");
  assert(!verified.inputSchema.required.includes("instance"));
  for (const bad of [{solver:"random"},{solver:null},{instance:""},{instance:null},{instance:{}},{path:"local"}]) {
    assert.equal((await verified.execute({...query,...bad})).status,"invalid_input");
  }
  const pair = {...request,mode:"behavior",baseline:"A",alternative:"B",property:"Safe",work_limit:"5000000"};
  for (const invalid of [{mode:"unknown"},{alternative:""},{baseline:" "},{property:0},{work_limit:"5000001"},{state:1}]) {
    assert.equal((await contrast.execute({...pair,...invalid})).status,"invalid_input");
  }
  for (const trace of ["",{}, "🚀".repeat(262145)]) {
    assert.equal((await diagram.execute({...request,trace,work_limit:"0"})).status,"invalid_input");
    assert.equal((await replay.execute({...request,trace,work_limit:"0"})).status,"invalid_input");
  }
  for (const args of [{}, {...request,path:"secret"}, {source:"\ud800"}, {source:"🚀".repeat(65537)}]) {
    assert.equal((await describe.execute(args)).status,"invalid_input");
  }
  for (const work_limit of [0,"-1","00","5000001","1e3"]) {
    assert.equal((await coverage.execute({...request,scenario:"A",property:"B",work_limit})).status,"invalid_input");
    assert.equal((await pendingCoverage.execute({...request,scenario:"A",property:"B",work_limit})).status,"invalid_input");
    assert.equal((await check.execute({...request,scenario:"A",property:"B",work_limit})).status,"invalid_input");
  }
  const controller = new AbortController();
  const pending = describe.execute(request,{signal:controller.signal});
  assert.equal((await describe.execute(request)).status,"busy");
  controller.abort();
  assert.equal((await pending).status,"cancelled");
  assert(workers[0].stopped);
  const second = describe.execute(request);
  workers[0].onmessage({data:{status:"declared"}});
  window.dispatchEvent(new Event("pagehide"));
  assert.equal((await second).status,"cancelled");
  assert.equal((await describe.execute(request)).status,"unavailable");
  window.dispatchEvent(Object.assign(new Event("pageshow"), {persisted:true}));
  await restored;
  assert.equal(tools.length,16);
  const valid = tools[8].execute(request);
  workers[2].onmessage({data:{status:"declared"}});
  assert.equal((await valid).status,"declared");
  assert(workers.every(worker=>worker.stopped));
});

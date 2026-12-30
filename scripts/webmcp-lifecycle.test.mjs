import assert from "node:assert/strict";
import test from "node:test";
import { continuationMatches, inspectionStatus } from "../crates/web/public/tool-evidence.js";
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
  assert.deepEqual(tools.map(tool=>tool.name),["describe","check","contrast","replay","replay_diagram","invariant_coverage","pending_coverage","check_verified","continuation_choices","continuation_check","inspect_property","resolve_bundle"].map(n=>"model_workbench_"+n));
  for (const bad of [{entry:"../x"},{entry:"a\n"},{entry:"x".repeat(65)},{bundle:{}},
      {bundle:"ä".repeat(1048577)},{source:"x"}]) {
    assert.equal((await tools.at(-1).execute({entry:"app",bundle:"{}",...bad})).status,"invalid_input");
  }
  const query = {...request,scenario:"A",property:"B",work_limit:"0",solver:"auto"};
  assert.equal(verified.name,"model_workbench_check_verified");
  assert(!verified.inputSchema.required.includes("instance"));
  for (const bad of [{solver:"random"},{solver:null},{instance:""},{instance:null},{instance:{}},{path:"local"}]) {
    assert.equal((await verified.execute({...query,...bad})).status,"invalid_input");
  }
  const branch = {...request,scenario:"A",property:"B",work_limit:"1",trace:"{}",instance:"{}",through:1};
  for (const bad of [{through:-1},{through:"1"},{through:2**32},{instance:undefined},{limit:0},{limit:65},{limit:1.5}]) {
    assert.equal((await tools[8].execute({...branch,limit:4,...bad})).status,"invalid_input");
  }
  for (const selected of ["null","{}",'{"action":"a","action":"b","arguments":[],"destination":[]}',"[".repeat(65537)]) {
    assert.equal((await tools[9].execute({...branch,selected})).status,"invalid_input");
  }
  const pair = {...request,mode:"behavior",baseline:"A",alternative:"B",property:"Safe",work_limit:"5000000"};
  assert.deepEqual(contrast.inputSchema.required,Object.keys(pair));
  for (const invalid of [{mode:"unknown"},{alternative:""},{baseline:" "},{property:0},{work_limit:"5000001"},{state:-1},{state:2**32},{state:"1"},{state:1.1},{baseline_trace:""},{instance:null}]) {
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
  assert.equal(tools.length,24);
  const valid = tools[12].execute(request);
  workers[2].onmessage({data:{status:"declared"}});
  assert.equal((await valid).status,"declared");
  assert(workers.every(worker=>worker.stopped));
});

test("continuation evidence stays bound to the exact branch and budget", () => {
  const selected = {action:"send",arguments:[],destination:[{name:"done",value:true}]};
  const input = {work_limit:"5",through:1,property:"Sent",scenario:"Fair",command:{kind:"check",selected}};
  const payload = {source_sha256:"s",scenario:"Fair",property:"Sent",model:"Delivery",bindings:[],
    lasso:{trigger:0,grounding:[],loop_start:1},witness:{initial:[],steps:[{},selected]}};
  input.trace = JSON.stringify({payload});
  const report = {kind:"continuation_check",selected,trace_sha256:"t",work:"5",through:1,
    outcome:"fair_failure",failure_trace:JSON.stringify({payload})};
  const accepts = patch => continuationMatches(input,{...report,...patch},"t","s");
  assert(accepts({}));
  for (const patch of [{through:0},{trace_sha256:"u"},{selected:{...selected,destination:[]}},
    {work:"6"},{work:"00"},{outcome:"cutoff"},{outcome:"unknown",failure_trace:null},
    {failure_trace:null},{failure_trace:"{"}]) assert(!accepts(patch));
  for (const change of [{source_sha256:"x"},{scenario:"Other"},{property:"Stale"},
    {model:"Wrong"},{bindings:[{}]},{lasso:{...payload.lasso,trigger:1}},
    {lasso:{...payload.lasso,grounding:[{}]}},{witness:{...payload.witness,initial:[{}]}},
    {lasso:null},{witness:{...payload.witness,steps:[selected,selected]}}]) {
    assert(!accepts({failure_trace:JSON.stringify({payload:{...payload,...change}})}));
  }
  for (const limit of [1,2,4,64]) {
    const request = {...input,command:{kind:"choices",limit}};
    const listed = {kind:"continuation_choices",through:1,trace_sha256:"t",work:"5",
      choices:Array(limit).fill(selected),completeness:"truncated"};
    const matches = patch => continuationMatches(request,{...listed,...patch},"t","s");
    assert(matches({}));
    assert(!matches({choices:[]}));
    assert(!matches({choices:[...listed.choices,selected]}));
    assert(!matches({completeness:"unknown"}));
    assert(!matches({completeness:"complete"}));
    assert(!matches({completeness:"complete",choices:[]}));
    assert(!matches({completeness:"cutoff"}));
    assert(matches({completeness:"cutoff",choices:[]}));
    const idle = {...selected,action:"@stutter"};
    assert(matches({completeness:"complete",choices:[idle]}));
    assert(!matches({choices:[...listed.choices.slice(1),idle]}));
    assert(!matches({completeness:"complete",choices:[idle,idle]}));
  }
});

test("static dependencies bind the selection and share one work budget", () => {
  const request = {scenario:"Base",property:"Safe",work_limit:"10"};
  const result = {
    schema:"model-workbench/property-influence/v1", analysis_work:"6", analysis_work_limit:"6",
    observations:{schema:"model-workbench/property-observations/v1",source_sha256:"source",
      scenario:"Base",property:"Safe",expression_work:"4",expression_work_limit:"10",
      sections:[{observation:{status:"known"}}],types:{status:"known"}},
    influence:{status:"known",upstream_state:["ready"],actions:[]}
  };
  const classify = report=>inspectionStatus(request,report,"source");
  assert.equal(classify(result),"inspected");
  for (const change of [{scenario:"Other"},{property:"Other"},{source_sha256:"stale"},
      {expression_work:"04"},{expression_work:"5"},{expression_work_limit:"11"}]) {
    assert.throws(()=>classify({...result,observations:{...result.observations,...change}}));
  }
  for (const change of [{analysis_work:"7"},{analysis_work_limit:"7"},{influence:{status:"ok"}}]) {
    assert.throws(()=>classify({...result,...change}));
  }
  for (const [diagnostic,status] of [["cutoff","cutoff"],["unsupported","unknown"]]) {
    assert.equal(classify({...result,influence:{status:"unknown",diagnostic}}),status);
  }
});

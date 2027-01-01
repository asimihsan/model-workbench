import {stagedModule} from "./staged-web-runtime.mjs";
import assert from "node:assert/strict";
import test from "node:test";
const {sealSummary} = await stagedModule("tool-summary.js");
const {executeTool, install} = await stagedModule("webmcp.js");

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
  assert.deepEqual(tools.map(tool=>tool.name),["describe","check","contrast","replay","replay_diagram","invariant_coverage","pending_coverage","check_verified","continuation_choices","continuation_check","inspect_fairness","inspect_reduction","check_reduced_safety","inspect_property","recording_response","recording_continuation","check_recording","compare_scenarios","check_all","shorten_loop","relax_fairness","compare_fairness","resolve_bundle"].map(n=>"model_workbench_"+n));
  assert.deepEqual(check.inputSchema.required,["source","scenario","property","work_limit"]);
  assert.deepEqual(check.inputSchema.properties.generation.enum,["auto","generic","structured","projected"]);
  assert.deepEqual(check.inputSchema.properties.execution.enum,["auto","enumerate"]);
  assert.equal(check.inputSchema.properties.include_trace?.type,"boolean");
  assert.equal(check.inputSchema.properties.include_instance?.type,"boolean");
  const workersBeforeOrdinary = workers.length;
  for (const options of [{include_instance:"true"},{include_instance:null},{include_trace:"true"},{include_trace:null},{generation:"enumerate"},{execution:"generic"},{execution:null},{generation:["auto"]}]) {
    assert.equal((await check.execute({...request,scenario:"A",property:"B",work_limit:"5",...options})).status,"invalid_input");
  }
  for (const key of ["generation","execution","include_trace","include_instance"]) {
    const result = await check.execute({...request,scenario:"A",property:"B",work_limit:"5",[key]:undefined});
    assert.equal(result.status,"invalid_input");
  }
  assert.equal(check.inputSchema.properties.canonical_keys.uniqueItems,true);
  for (const canonical_keys of [null,"name",[],[" "],["name","name"],["name",1],
      Array.from({length:33},(_,i)=>"K"+i)]) {
    assert.equal((await check.execute({...request,scenario:"A",property:"B",work_limit:"5",canonical_keys})).status,"invalid_input");
  }
  assert.equal(workers.length, workersBeforeOrdinary);
  const plan = tools.find(t=>t.name==="model_workbench_inspect_reduction");
  const peers = {sort:"Peer",members:["A","B"]};
  for (const classes of [null,[null],[peers,peers],[{...peers,extra:0}],[{...peers,members:["A","A"]}],
      [{...peers,members:["A",null]}],[{...peers,members:["A"]}],
      [peers,{sort:"Other",members:Array.from({length:17},(_,i)=>String(i))}]]) {
    assert.equal((await plan.execute({...request,scenario:"A",property:"B",work_limit:"5",classes})).status,"invalid_input");
  }
  const count = tools.length;
  const workersBeforeInvalidMemberLengths = workers.length;
  for (const length of ["2",2.5]) {
    const members = new Proxy(["x","y","z"],{
      get(target,key,receiver) { return key === "length" ? length : Reflect.get(target,key,receiver); },
    });
    const result = await plan.execute({...request,scenario:"A",property:"B",work_limit:"5",
      classes:[{sort:"S",members}]});
    assert.equal(result.status,"invalid_input");
  }
  assert.equal(workers.length,workersBeforeInvalidMemberLengths);
  const comparison = tools.find(t=>t.name==="model_workbench_compare_fairness");
  for (const bad of [{scenarios:[]},{scenarios:Array(65).fill("X")},{scenarios:[" "]},
      {scenarios:[1]},{coordinates:null},{coordinates:[]},{coordinates:[[0.5]]},
      {coordinates:[[-1]]},{coordinates:[[256]]},{coordinates:[Array(65).fill(0)]},
      {scenarios:["X","Y"],coordinates:[[0],[0]]},{scenarios:["X","Y"],coordinates:[[0],[1,2]]},
      {scenarios:["X","X"],coordinates:[[0],[1]]},{instance:null},{reuse_graph:"true"},{work_limit:"5000001"}]) {
    assert.equal((await comparison.execute({...request,property:"P",scenarios:["X"],work_limit:"1",...bad})).status,"invalid_input");
  }
  const scenariosTool = tools.find(t=>t.name==="model_workbench_compare_scenarios");
  assert.deepEqual(scenariosTool.inputSchema.required,["source","property","scenarios","solver","work_limit"]);
  for (const scenarios of [[],["X"],["X","X"],["X",null],["X"," "],Array.from({length:33},(_,i)=>"F"+i)]) {
    const args={...request,scenarios,property:"P",solver:"auto",work_limit:"1"};
    assert.equal((await scenariosTool.execute(args)).status,"invalid_input");
  }
  const batch = tools.find(t=>t.name==="model_workbench_check_all");
  for (const share_safety of ["true",null,0]) {
    assert.equal((await batch.execute({...request,solver:"auto",work_limit:"1",share_safety})).status,"invalid_input");
  }
  assert.deepEqual(batch.inputSchema.required,["source","solver","work_limit"]);
  for (const key of ["scenarios","properties"]) {
    for (const bad of [[],["X","X"],[" "],["X",1],"X",null,
        Array.from({length:33},(_,i)=>"F"+i)]) {
      assert.equal((await batch.execute({...request,solver:"auto",work_limit:"1",[key]:bad})).status,"invalid_input");
    }
  }
  const raw = tools.find(t=>t.name==="model_workbench_check_recording");
  const sample = {...request,scenario:"Safe",mapping:"{}",mapping_kind:"observation",recording:"{}",work_limit:"1"};
  for (const bad of [{mapping_kind:"automatic"},{mapping:"ä".repeat(32769)},
      {recording:"ä".repeat(131073)},{recording:{}},{recording_report:"{}"}]) {
    assert.equal((await raw.execute({...sample,...bad})).status,"invalid_input");
  }
  for (const bad of [{entry:"../x"},{entry:"a\n"},{entry:"x".repeat(65)},{bundle:{}},
      {bundle:"ä".repeat(1048577)},{source:"x"}]) {
    assert.equal((await tools.at(-1).execute({entry:"app",bundle:"{}",...bad})).status,"invalid_input");
  }
  const observed = {...request,recording_report:"{}",grounding:"[]",property:"Response",work_limit:"1"};
  const observe = tools.find(t=>t.name==="model_workbench_recording_response");
  const future = tools.find(t=>t.name==="model_workbench_recording_continuation");
  for (const grounding of ["null","{}",'[{"name":"a","name":"b"}]',"[".repeat(65537),[]]) {
    assert.equal((await observe.execute({...observed,grounding})).status,"invalid_input");
  }
  const workersBeforeMalformedGrounding = workers.length;
  for (const grounding of [
    "[1]",
    '[{"name":"r","value":{"kind":"nat","value":4294967296}}]',
    String.raw`[{"name":"r","value":{"kind":"atom","value":{"sort":"R","name":"\ud800"}}}]`,
  ]) {
    assert.equal((await observe.execute({...observed,grounding})).status,"invalid_input");
    assert.equal((await future.execute({...observed,grounding,trigger:0})).status,"invalid_input");
  }
  assert.equal(workers.length,workersBeforeMalformedGrounding);
  for (const trigger of [-1,257,"1",1.5,undefined]) {
    assert.equal((await future.execute({...observed,trigger})).status,"invalid_input");
  }
  const query = {...request,scenario:"A",property:"B",work_limit:"0",solver:"auto"};
  assert.equal(verified.name,"model_workbench_check_verified");
  assert(!verified.inputSchema.required.includes("instance"));
  const workersBeforeVerified = workers.length;
  for (const bad of [
    {solver:"random"},{solver:null},{instance:""},{instance:null},{instance:{}},{path:"local"},
    {work_limit:"5000001"},{source:"🙂".repeat(65537)},{scenario:"\ud800"},{instance:"x".repeat(1048577)},
  ]) {
    assert.equal((await verified.execute({...query,...bad})).status,"invalid_input");
  }
  assert.equal(workers.length, workersBeforeVerified);
  const branch = {...request,scenario:"A",property:"B",work_limit:"1",trace:"{}",instance:"{}",through:1};
  for (const bad of [{through:-1},{through:"1"},{through:2**32},{instance:undefined},{limit:0},{limit:65},{limit:1.5}]) {
    assert.equal((await tools[8].execute({...branch,limit:4,...bad})).status,"invalid_input");
  }
  for (const selected of ["null","{}",'{"action":"a","action":"b","arguments":[],"destination":[]}',"[".repeat(65537)]) {
    assert.equal((await tools[9].execute({...branch,selected})).status,"invalid_input");
  }
  const workersBeforeMalformedStep = workers.length;
  for (const selected of [
    String.raw`{"action":"\ud800","arguments":[],"destination":[]}`,
    String.raw`{"action":"go","arguments":[],"destination":[{"name":"v","value":{"kind":"atom","value":{"sort":"A","name":"\udfff"}}}]}`,
    '{"action":"go","arguments":[1],"destination":[]}',
    '{"action":"go","arguments":[],"destination":[],"extra":true}',
    '{"action":"go","arguments":[],"destination":[{"name":"v","value":{"kind":"nat","value":4294967296}}]}',
  ]) {
    assert.equal((await tools[9].execute({...branch,selected})).status,"invalid_input");
  }
  assert.equal(workers.length,workersBeforeMalformedStep);
  const pair = {...request,mode:"behavior",baseline:"A",alternative:"B",property:"Safe",work_limit:"5000000"};
  assert.deepEqual(contrast.inputSchema.required,Object.keys(pair));
  for (const invalid of [{observables:[]},{observables:"phase"},{observables:["phase","phase"]},
      {observables:[" "]},{observables:[1]},{observables:["bad"],mode:"fairness"},
      {observables:Array.from({length:17},(_,i)=>"v"+i)},{mode:"unknown"},{alternative:""},{baseline:" "},{property:0},{work_limit:"5000001"},{state:-1},{state:2**32},{state:"1"},{state:1.1},{baseline_trace:""},{instance:null}]) {
    assert.equal((await contrast.execute({...pair,...invalid})).status,"invalid_input");
  }
  const workersBeforeReplay = workers.length;
  const replayArgs = {...request,trace:"t",work_limit:"0"};
  assert.equal((await replay.execute({...replayArgs,guard_work_limit:"0"})).status,"invalid_input");
  assert.equal((await replay.execute({...replayArgs,explain_fairness:false,guard_work_limit:"0"})).status,"invalid_input");
  assert.equal((await diagram.execute({...replayArgs,detail:null})).status,"invalid_input");
  assert.equal((await tools.find(tool=>tool.name === "model_workbench_shorten_loop")
    .execute({...replayArgs,trace:"🙂".repeat(262145)})).status,"invalid_input");
  assert.equal(workers.length, workersBeforeReplay);
  for (const trace of ["",{}, "🚀".repeat(262145)]) {
    assert.equal((await diagram.execute({...request,trace,work_limit:"0"})).status,"invalid_input");
    assert.equal((await replay.execute({...request,trace,work_limit:"0"})).status,"invalid_input");
  }
  assert.deepEqual(describe.inputSchema.required, ["source"]);
  assert.equal(describe.inputSchema.properties.include_action_locations.type, "boolean");
  for (const invalid of [0, "true", null, [], {}]) {
    assert.equal((await describe.execute({...request,include_action_locations:invalid})).status,"invalid_input");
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
  assert.equal(tools.length,2*count);
  const valid = tools[count].execute(request);
  workers[2].onmessage({data:await sealSummary(workers[2].input,{status:"declared"})});
  assert.equal((await valid).status,"declared");
  assert(workers.every(worker=>worker.stopped));
});

test("first-party dispatch requires an exact string operation", () => {
  const args = {source: "model Test {}"};
  const signal = AbortSignal.abort();
  assert.deepEqual(executeTool(["describe"], args, signal), {status: "invalid_input"});
  assert.deepEqual(executeTool("describe", args, signal), {status: "cancelled"});
});

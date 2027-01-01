import {stagedModule} from "./staged-web-runtime.mjs";
import assert from "node:assert/strict";
import test from "node:test";
const {generationMatches,continuationMatches,receiptResult,ordinaryTraceMatches} = await stagedModule("tool-evidence.js");
const {sealSummary,readSummary} = await stagedModule("tool-summary.js");
const {install} = await stagedModule("webmcp.js");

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

test("only a cutoff before exploration can lack a requested structured generator", () => {
  const counters = ["candidates_started","admissible_instances","states","named_edges","transition_work"];
  const stats = Object.fromEntries(counters.map(key => [key,"0"]));
  const early = {engine:"generic",coverage:"labeled",outcome:"cutoff",stats};
  assert(generationMatches("structured",early));
  assert(generationMatches("auto",early,true));
  assert(!generationMatches("auto",{...early,engine:"structured"},true));
  assert(!generationMatches("structured",{...early,coverage:"representatives"},true));
  assert(!generationMatches("auto",{...early,outcome:"instance_found"},true));
  assert(!generationMatches("auto",{...early,coverage:"representatives"}));
  assert(!generationMatches("projected",{...early,coverage:"representatives"},true));
  assert(!generationMatches("auto",{...early,stats:{...stats,candidates_started:"1"}},true));
  assert(!generationMatches("generic",{...early,engine:"structured"}));
  assert(!generationMatches("structured",{...early,outcome:"instance_not_found"}));
  for (const key of counters) {
    for (const changed of ["1",0,null,undefined]) {
      assert(!generationMatches("structured",{...early,stats:{...stats,[key]:changed}}));
    }
  }
});

test("a matching receipt from another coordinate order cannot answer the current query", async () => {
  const digest = async text => new Uint8Array(await crypto.subtle.digest("SHA-256",new TextEncoder().encode(text))).toHex();
  const request = {operation:"compare_fairness",source:"fixture",property:"Progress",
    scenarios:["Weak","Strong"],coordinates:[[0],[1]],work_limit:"10"};
  const scenarios = request.scenarios.map((scenario,ordinal)=>({scenario,ordinal,coordinates:[ordinal]}));
  const raw = JSON.stringify({ok:true,report:{kind:"fairness_comparison_v1",pin_sha256:null,comparison:{
    source_sha256:await digest(request.source),schema:"model-workbench/fairness/v1",
    request:{mode:"settings",order:"caller_coordinates",universe:"listed",scenarios,property:"Progress",
      instance_requested:false,reuse_graph:true,work_limit:"10"},
    rows:scenarios.map(({scenario,ordinal,coordinates})=>({scenario,ordinal,setting:{coordinates}})),
    summary:{comparison:"complete",evidence:"complete"}
  }}});
  const packet = {raw,presentation_sha256:await digest(raw)};
  assert.equal((await receiptResult(packet,request)).status,"compared");
  await assert.rejects(receiptResult(packet,{...request,coordinates:[[1],[0]]}));
  await assert.rejects(receiptResult(packet,{...request,coordinates:undefined}));
  // A new digest covers the changed packet. The input and row must each
  // independently identify the coordinates supplied to this invocation.
  for (const mutate of [report=>report.request.scenarios[1],report=>report.rows[1].setting]) {
    const changed = JSON.parse(raw);
    mutate(changed.report.comparison).coordinates = [2];
    const revised = JSON.stringify(changed);
    await assert.rejects(receiptResult({raw:revised,presentation_sha256:await digest(revised)},request));
  }
});

test("single edits bind the baseline, scenario, property, pin and allowance",async()=>{
  const digest = async text => new Uint8Array(await crypto.subtle.digest("SHA-256",new TextEncoder().encode(text))).toHex();
  const request={operation:"relax_fairness",source:"fixture",scenario:"Original",property:"Progress",work_limit:"0"};
  const relaxation={instance:{bindings:[]},schema:"model-workbench/fairness-relaxation/v1",source_sha256:await digest(request.source),
    pin_sha256:null,scenario:"Original",property:"Progress",work_limit:"0",inspection_limit:"5000000",
    inspection_work:"2",rules:[],remaining:"0",check_work:"0",verified_replay_work:"0",combinations_tested:false,comparison:"partial",evidence:"complete",
    rows:[{ordinal:0,edit:{operation:"baseline"},work:"0",assessment:{status:"unstarted"}}]};
  async function packet(){
    const raw=JSON.stringify({ok:true,report:{kind:"fairness_relaxation_v1",relaxation}});
    return {raw,presentation_sha256:await digest(raw)};
  }
  const valid=await packet();
  assert.equal((await receiptResult(valid,request)).status,"incomplete");
  for(const change of [{source:"other"},{scenario:"Other"},{property:"Other"},{instance:"pin"},{work_limit:"1"}])
    await assert.rejects(receiptResult(valid,{...request,...change}));
  relaxation.combinations_tested=true;
  await assert.rejects(receiptResult(await packet(),request));
  relaxation.combinations_tested=false;
  relaxation.comparison="complete";
  await assert.rejects(receiptResult(await packet(),request));
  const diagnostic={status:"diagnostic",message:"invalid",source_sha256:await digest("other")};
  await assert.rejects(receiptResult(diagnostic,request));
  request.work_limit=relaxation.work_limit=relaxation.remaining="5";
  const row=relaxation.rows[0];
  row.assessment={status:"checked",source_sha256:relaxation.source_sha256,result:{verdict:"holds"}};
  await assert.rejects(receiptResult(await packet(),request));
  row.work=relaxation.check_work="5";
  relaxation.remaining="0";
  row.assessment.result.replay={status:"unstarted"};
  await assert.rejects(receiptResult(await packet(),request));
});

test("a selected fairness pair binds both artifacts to its row and respects the final byte limit",async()=>{
  const encode=s=>new TextEncoder().encode(s);
  const digest=async s=>new Uint8Array(await crypto.subtle.digest("SHA-256",encode(s))).toHex();
  const request={operation:"relax_fairness",source:"fixture",scenario:"S",property:"Progress",work_limit:"2",evidence_row:0};
  const artifact={status:"pair",source:request.source,trace:JSON.stringify({payload:{
    bindings:[],scenario:"S",property:"Progress",source_sha256:await digest(request.source),note:"é\"\n"}})};
  const replay={status:"verified",verified_work:"1",trace_sha256:await digest(artifact.trace)};
  const source_sha256=await digest(request.source);
  const row={ordinal:0,edit:{operation:"baseline"},work:"1",assessment:{status:"checked",source_sha256,
    result:{verdict:"violation",replay}}};
  const relaxation={instance:{bindings:[]},schema:"model-workbench/fairness-relaxation/v1",source_sha256,pin_sha256:null,
    scenario:"S",property:"Progress",work_limit:"2",inspection_limit:"5000000",inspection_work:"2",rules:[],
    remaining:"0",check_work:"1",verified_replay_work:"1",combinations_tested:false,comparison:"complete",evidence:"complete",rows:[row]};
  const selected_evidence={ordinal:0,artifact};
  const report={kind:"fairness_relaxation_v1",relaxation,selected_evidence};
  async function packet(selected=selected_evidence){
    const raw=JSON.stringify({ok:true,report:{...report,selected_evidence:selected}});
    return {raw,presentation_sha256:await digest(raw)};
  }
  const valid=await packet();
  const full=await receiptResult(valid,request);
  assert.equal(full.status,"compared");
  await assert.rejects(receiptResult(valid,{...request,evidence_row:1}));
  await assert.rejects(receiptResult(valid,{...request,evidence_row:undefined}));
  for(const substitute of [{source:"other"},{trace:"other"},{status:"unresolved"},{extra:true}]) {
    await assert.rejects(receiptResult(await packet({ordinal:0,artifact:{...artifact,...substitute}}),request));
  }
  artifact.trace+=" ".repeat(65536-encode(JSON.stringify(full)).length);
  replay.trace_sha256=await digest(artifact.trace);
  assert.equal(encode(JSON.stringify(await receiptResult(await packet(),request))).length,65536);
  artifact.trace+=" ";
  replay.trace_sha256=await digest(artifact.trace);
  assert.deepEqual(await receiptResult(await packet(),request),{status:"output_limit"});
});

test("recomputed receipts cannot swap scheduling rows or return unusable text",async()=>{
  const digest=async s=>new Uint8Array(await crypto.subtle.digest("SHA-256",new TextEncoder().encode(s))).toHex();
  const request={operation:"relax_fairness",source:"baseline",scenario:"S",property:"P",work_limit:"5",evidence_row:1};
  const sources=["baseline","warmup �","ledger"];
  const traces=await Promise.all(sources.map(async source=>JSON.stringify({payload:{
    bindings:[],source_sha256:await digest(source),scenario:"S",property:"P"}})));
  const rows=await Promise.all(sources.map(async(source,ordinal)=>({
    ordinal,work:"1",edit:ordinal ? {operation:"drop",label:String(ordinal)} : {operation:"baseline"},
    assessment:{status:"checked",source_sha256:await digest(source),
      result:ordinal ? {verdict:"violation",replay:{status:"verified",verified_work:"1",
        trace_sha256:await digest(traces[ordinal])}} : {verdict:"holds"}}
  })));
  const relaxation={instance:{bindings:[]},schema:"model-workbench/fairness-relaxation/v1",source_sha256:rows[0].assessment.source_sha256,
    pin_sha256:null,scenario:"S",property:"P",work_limit:"5",inspection_limit:"5000000",inspection_work:"2",
    rules:["1","2"].map(label=>({label,strength:"weak"})),remaining:"0",check_work:"3",verified_replay_work:"2",
    combinations_tested:false,comparison:"complete",evidence:"complete",rows};
  const original={ok:true,report:{kind:"fairness_relaxation_v1",relaxation,
    selected_evidence:{ordinal:1,artifact:{status:"pair",source:sources[1],trace:traces[1]}}}};
  async function read(value){
    const raw=JSON.stringify(value);
    return receiptResult({raw,presentation_sha256:await digest(raw)},request);
  }
  assert.equal((await read(original)).status,"compared");
  const accepted=[];
  for(const fault of ["source","trace","both","surrogate","error","stale","swap","scenario","property"]){
    const changed=structuredClone(original);
    const {selected_evidence:{artifact},relaxation:r}=changed.report;
    const assessment=r.rows[1].assessment;
    if(fault==="source" || fault==="both"){
      assessment.source_sha256=r.rows[2].assessment.source_sha256;
      artifact.source=sources[2];
    }
    if(fault==="trace" || fault==="both"){
      assessment.result.replay=r.rows[2].assessment.result.replay;
      artifact.trace=traces[2];
    }
    if(fault==="swap") {
      const other=r.rows[2].assessment.result;
      [assessment.result.replay,other.replay]=[other.replay,assessment.result.replay];
      artifact.trace=traces[2];
    }
    if(fault==="scenario" || fault==="property"){
      const trace=JSON.parse(artifact.trace);
      trace.payload[fault]="Other";
      artifact.trace=JSON.stringify(trace);
      assessment.result.replay.trace_sha256=await digest(artifact.trace);
    }
    if(fault==="surrogate") artifact.source="warmup \ud800";
    if(fault==="error") changed.error={message:"failed"};
    if(fault==="stale"){
      r.rows[2].assessment.status="failed";
      r.comparison="partial";
      r.verified_replay_work="1";
      r.remaining="1";
    }
    try {await read(changed);accepted.push(fault);} catch {}
  }
  assert.deepEqual(accepted,[]);
});

test("reduction planning binds the model, classes, budgets and partition without a verdict", async () => {
  const digest = async text => new Uint8Array(await crypto.subtle.digest("SHA-256",new TextEncoder().encode(text))).toHex();
  const request = {operation:"inspect_reduction", source:"fixture", request:{
    scenario:"S",property:"Invariant",work_limit:"100",analysis_work_limit:"10",
    classes:[{sort:"Peer",members:["A","B"]}]}};
  const report = {schema:"model-workbench/reduction-plan/v1",engine:{version:"0.1.0",revision:null},source_sha256:await digest(request.source),
    request:request.request,work:"18",decision:{status:"ready",required_state:["peer"],omitted_state:["scratch"]}};
  const packet = async changes=>{
    const raw = JSON.stringify({ok:true,report:{...report,...changes}});
    return {raw,presentation_sha256:await digest(raw)};
  };
  const valid = await packet({});
  assert.equal((await receiptResult(valid,request)).status,"ready");
  for (const field of [{property:"Other"},{scenario:"Free"},{work_limit:"101"},
      {analysis_work_limit:"9"},{classes:[]},{classes:[{sort:"Peer",members:["B","C"]}]}]) {
    await assert.rejects(receiptResult(valid,{...request,request:{...request.request,...field}}));
  }
  for (const change of [{source_sha256:await digest("different")},{work:"0"},{work:"101"},
      {decision:{...report.decision,omitted_state:["peer"]}},
      {decision:{...report.decision,verdict:"holds"}},{decision:{status:"cutoff",phase:"traversal"}},
      {decision:{status:"unknown"}},{verdict:"holds"},{engine:undefined},
      {decision:{...report.decision,phase:"traversal"}},
      {decision:{status:"declined",reason:"unknown",detail:null}},
      ...["10","100"].map(work=>({work,decision:{status:"cutoff",phase:"dependency_analysis"}}))
  ]) await assert.rejects(receiptResult(await packet(change),request));
});

test("recording evidence binds the work allowance and exact recording, model and mapping",async ()=>{
  const digest=async text=>new Uint8Array(await crypto.subtle.digest("SHA-256",new TextEncoder().encode(text))).toHex();
  const request={operation:"check_recording",source:"fixture",mapping:"{}",recording:"[]",
    scenario:"Safe",mapping_kind:"observation",work_limit:"2559"};
  const report={schema:"model-workbench/recording-check/v1",source_sha256:await digest(request.source),
    mapping_sha256:await digest(request.mapping),recording_sha256:await digest(request.recording),
    scenario:"Safe",work:"2559",work_limit:"2559",result:{status:"matched"}};
  const raw=JSON.stringify({ok:true,report});
  const packet={raw,presentation_sha256:await digest(raw)};
  assert.equal((await receiptResult(packet,request)).status,"matched");
  for(const change of [{work_limit:"1"},{source:"fixture "},{scenario:"Split"},
      {mapping:"{} "},{recording:"[] "},{mapping_kind:"operation"}]){
    await assert.rejects(receiptResult(packet,{...request,...change}));
  }
  const changed=JSON.stringify({ok:true,report:{...report,work:"1",work_limit:"1"}});
  await assert.rejects(receiptResult({...packet,raw:changed},{...request,work_limit:"1"}));
});

test("ordinary trace export binds the original witness, selection and source", async () => {
  const {createHash} = await import("node:crypto");
  const digest = text => createHash("sha256").update(text).digest("hex");
  const hash = digest("example");
  const selection = {model:"Switch",scenario:"S",property:"Off",bindings:[{name:"policy",value:true}]};
  const instance = {bindings:[...selection.bindings,{name:"free",value:false}]};
  const witness = {initial:[],steps:[{action:"flip"}]};
  const original = {source_sha256:hash,...selection,...instance,witness};
  const report = {selection,instance,witness,lasso:null,outcome:"violation"};
  const matches = async (payload,sha256=digest(JSON.stringify(payload))) =>
    ordinaryTraceMatches({...report,trace:JSON.stringify({version:1,sha256,payload})},hash,digest);
  assert(await matches(original));
  assert(!await matches(original,"0".repeat(64)));
  assert(!await ordinaryTraceMatches({...report,stats:{states:"8"},trace:null},hash,digest));
  assert(await ordinaryTraceMatches({...report,stats:{states:"0"},trace:null},hash,digest));
  for (const changes of [{source_sha256:digest("another")},{scenario:"Other"},{property:"On"},
    {model:"Other"},{bindings:[{}]},{bindings:[{name:"policy",value:false}]},{lasso:null},{lasso:{loop_start:0}}]) {
    assert(!await matches({...original,...changes}));
  }
});

test("coverage receipts bind one exact query and never upgrade a cutoff", async () => {
  const {createHash} = await import("node:crypto");
  const hash = text => createHash("sha256").update(text).digest("hex");
  const source = "model Test {}";
  const source_sha256 = hash(source);
  for (const operation of ["pending_coverage","invariant_coverage"]) {
    const question = {scenario:"Broken",property:"Delivery",work_limit:"3"};
    const request = {operation,source,...question};
    const pending = operation === "pending_coverage";
    const table = pending ? {rows:[],exhaustive:false} :
      {actions:{exhaustive:false,initialized_instances:"0",rows:[]},
       branches:{status:"unsupported",reason:"No probe"}};
    const report = {...question,...table,source_sha256,kind:operation+"_v1",
      verdict:"cutoff",states:"0",work:"3"};
    function packet(change={}) {
      const raw = JSON.stringify({ok:true,report:{...report,...change}});
      return {raw,presentation_sha256:hash(raw)};
    }
    const original = packet();
    assert.deepEqual(await receiptResult(original,request),{status:"cutoff",source_sha256,report});
    for (const change of [{source:source+" "},{scenario:"Fixed"},{property:"Different"},{work_limit:"4"},
        {operation:pending?"invariant_coverage":"pending_coverage"}])
      await assert.rejects(receiptResult(original,{...request,...change}));
    for (const change of [{work:"4"},{verdict:"unknown"},{verdict:"violation"},
        {states:"1",work:"0"},{states:"01"},{states:undefined},{states:"18446744073709551616"},pending?{exhaustive:true}:
        {actions:{...table.actions,exhaustive:true}}])
      await assert.rejects(receiptResult(packet(change),request));
    const holds = packet({verdict:"holds"});
    if (pending) await assert.rejects(receiptResult(holds,request));
    else assert.equal((await receiptResult(holds,request)).status,"checked");
    await assert.rejects(receiptResult({...original,raw:holds.raw},request));
    const name = "Å";
    const row = pending ? {action:name,named:"0",pending:"0",discharging:"0"} :
      {action:name,named:"0",changing:"0",finding:"unknown"};
    (pending ? table.rows : table.actions.rows).push(row);
    const size = Buffer.byteLength(JSON.stringify({status:"cutoff",source_sha256,report}));
    row.action += "a".repeat(65536-size);
    assert.equal(Buffer.byteLength(JSON.stringify(await receiptResult(packet(),request))),65536);
    row.action += "a";
    assert.deepEqual(await receiptResult(packet(),request),{status:"output_limit"});
  }
});

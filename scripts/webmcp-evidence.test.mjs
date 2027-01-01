import {stagedModule} from "./staged-web-runtime.mjs";
import assert from "node:assert/strict";
import test from "node:test";
import {readFile} from "node:fs/promises";
const {generationMatches,fairnessInspectionMatches,continuationMatches,recordingMatches,receiptResult,ordinarySummary,ordinaryTraceMatches} = await stagedModule("tool-evidence.js", {wire: true});

const {tracePayload} = await stagedModule("tool-evidence-checks.js");

test("finite trace payload projection preserves record and positional witnesses", () => {
  const witness = {initial: [{name: "ready", value: true}], steps: []};
  const expected = {source_sha256: "s", model: "M", scenario: "S", property: "P", bindings: [], witness};
  const tuple = ["s", "M", "S", "P", [], [witness.initial, witness.steps]];
  assert.deepEqual(tracePayload(JSON.stringify({payload: expected})), expected);
  assert.deepEqual(tracePayload(JSON.stringify([1, "digest", tuple])), expected);
  for (const malformed of [{payload: null}, {payload: 0}, [1, "digest", null]]) {
    assert.throws(() => tracePayload(JSON.stringify(malformed)), /Invalid trace payload/);
  }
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

test("continuation evidence requires a normalized allowance and structured loop witness", () => {
  const selected = {action:"next",arguments:[],destination:[]};
  const witness = {initial:[],steps:[selected]};
  const payload = {source_sha256:"s",scenario:"S",property:"P",model:"M",bindings:[],
    lasso:{trigger:0,grounding:[],loop_start:0},witness};
  const trace = JSON.stringify({payload});
  const request = {scenario:"S",property:"P",trace,through:0,work_limit:"0",command:{kind:"check",selected}};
  const report = {kind:"continuation_check",trace_sha256:"t",through:0,work:"0",
    outcome:"fair_failure",selected,failure_trace:trace};
  assert(continuationMatches(request,report,"t","s"));
  for (const work_limit of [undefined,null])
    assert.equal(continuationMatches({...request,work_limit},report,"t","s"),false);
  for (const broken of [{...payload,witness:{...witness,initial:""}},
    {...payload,lasso:{...payload.lasso,grounding:{}}}]) {
    const trace = JSON.stringify({payload:broken});
    assert.equal(continuationMatches({...request,trace},{...report,failure_trace:trace},"t","s"),false);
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
  // Native parity fixture for a pinned comparison of two fairness settings.
  const {request,expected} = JSON.parse(await readFile(
    new URL("./fixtures/webmcp-fairness-comparison.json",import.meta.url),"utf8"));
  const raw = JSON.stringify(expected);
  const packet = {raw,presentation_sha256:await digest(raw)};
  assert.equal((await receiptResult(packet,request)).status,"compared");
  await assert.rejects(receiptResult(packet,{...request,coordinates:[[1],[0]]}));
  await assert.rejects(receiptResult(packet,{...request,coordinates:undefined}));
  await assert.rejects(receiptResult(packet,{...request,instance:undefined}));
  await assert.rejects(receiptResult(packet,{...request,instance:request.instance+"\n"}));
  const mutable = structuredClone(request);
  const receipt = receiptResult(packet,mutable);
  mutable.scenarios.reverse();
  mutable.coordinates[0][0] = 2;
  assert.equal((await receipt).status,"compared");
  const extra = structuredClone(expected);
  extra.report.comparison.rows[0].unexpected = true;
  const extraRaw = JSON.stringify(extra);
  await assert.rejects(receiptResult({raw:extraRaw,presentation_sha256:await digest(extraRaw)},request));
  // A new digest covers the changed packet. The input and row must each
  // independently identify the coordinates supplied to this invocation.
  for (const mutate of [report=>report.request.scenarios[1],report=>report.rows[1].setting]) {
    const changed = JSON.parse(raw);
    mutate(changed.report.comparison).coordinates = [2];
    const revised = JSON.stringify(changed);
    await assert.rejects(receiptResult({raw:revised,presentation_sha256:await digest(revised)},request));
  }
});

function triggerCoverage(holds) {
  return {status:"observed",exhaustive:holds,admissible_instances:"1",initialized_instances:"1",
    responses:[{immediate:"0",no_trigger:holds?"1":"0",pending:holds?"0":"1",pending_seeds:holds?"0":"1"}]};
}

test("fairness inspection binds the pin, byte spans and first occurrence of obligations", () => {
  const instance = {scope:{Peer:["P"]},bindings:[]};
  const request = {operation:"inspect_fairness",source:"éw",scenario:"S",property:"P",work_limit:"3",
    instance:JSON.stringify({payload:{source_sha256:"s",instance}})};
  const weak = {strength:"weak",span:{start:"0",end:"3"},obligation_indices:[0,0,1]};
  const empty = {strength:"strong",span:{start:"0",end:"2"},obligation_indices:[]};
  const report = {kind:"fairness_assumptions_v1",source_sha256:"s",scenario:"S",property:"P",work_limit:"3",
    assumptions:{instance,work:"3",groups:[weak,empty],obligations:[{strength:"weak"},{strength:"weak"}]}};
  assert(fairnessInspectionMatches(request,report,"s"));
  const accepts = changed => fairnessInspectionMatches(request,{...report,assumptions:{...report.assumptions,...changed}},"s");
  for (const group of [{...weak,obligation_indices:[1,0]},{...weak,obligation_indices:[0]},
    {...weak,strength:"strong"},{...weak,span:{start:"3",end:"3"}},{...weak,span:{start:"0",end:"4"}}]) {
    assert.equal(accepts({groups:[group,empty]}),false);
  }
  for (const pin of [null,{}, {payload:false}, {payload:{source_sha256:"other",instance}},
    {payload:{source_sha256:"s",instance:{...instance,scope:{}}}}]) {
    assert.equal(fairnessInspectionMatches({...request,instance:JSON.stringify(pin)},report,"s"),false);
  }
});

test("single edits bind the baseline, scenario, property, pin and allowance",async()=>{
  const digest = async text => new Uint8Array(await crypto.subtle.digest("SHA-256",new TextEncoder().encode(text))).toHex();
  const request={operation:"relax_fairness",source:"fixture",scenario:"Original",property:"Progress",work_limit:"0"};
  const relaxation={instance:{bindings:[],scope:{}},unlabeled_untested:0,schema:"model-workbench/fairness-relaxation/v1",source_sha256:await digest(request.source),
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
  row.assessment={status:"checked",source_sha256:relaxation.source_sha256,
    trigger_coverage:triggerCoverage(true),result:{verdict:"holds"}};
  await assert.rejects(receiptResult(await packet(),request));
  row.work=relaxation.check_work="5";
  relaxation.remaining="0";
  row.assessment.result.replay={status:"unstarted"};
  await assert.rejects(receiptResult(await packet(),request));
});

test("a selected fairness pair binds both artifacts to its row and respects the final byte limit",async()=>{
  const encode=s=>new TextEncoder().encode(s);
  const digest=async s=>new Uint8Array(await crypto.subtle.digest("SHA-256",encode(s))).toHex();
  const request={operation:"relax_fairness",source:"fixture",scenario:"S",property:"Progress",work_limit:"3",evidence_row:0};
  const artifact={status:"pair",source:request.source,trace:JSON.stringify({payload:{
    bindings:[],scenario:"S",property:"Progress",source_sha256:await digest(request.source),note:"é\"\n"}})};
  const replay={status:"verified",verified_work:"1",trace_sha256:await digest(artifact.trace)};
  const source_sha256=await digest(request.source);
  const row={ordinal:0,edit:{operation:"baseline"},work:"2",assessment:{status:"checked",source_sha256,trigger_coverage:triggerCoverage(false),
    result:{verdict:"violation",replay}}};
  const relaxation={instance:{bindings:[],scope:{}},unlabeled_untested:0,schema:"model-workbench/fairness-relaxation/v1",source_sha256,pin_sha256:null,
    scenario:"S",property:"Progress",work_limit:"3",inspection_limit:"5000000",inspection_work:"2",rules:[],
    remaining:"0",check_work:"2",verified_replay_work:"1",combinations_tested:false,comparison:"complete",evidence:"complete",rows:[row]};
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
  const request={operation:"relax_fairness",source:"baseline",scenario:"S",property:"P",work_limit:"8",evidence_row:1};
  const sources=["baseline","warmup �","ledger"];
  const traces=await Promise.all(sources.map(async source=>JSON.stringify({payload:{
    bindings:[],source_sha256:await digest(source),scenario:"S",property:"P"}})));
  const rows=await Promise.all(sources.map(async(source,ordinal)=>({
    ordinal,work:"2",edit:ordinal ? {operation:"drop",label:String(ordinal),unchanged_grounded_obligations:false} : {operation:"baseline"},
    assessment:{status:"checked",source_sha256:await digest(source),trigger_coverage:triggerCoverage(!ordinal),
      result:ordinal ? {verdict:"violation",replay:{status:"verified",verified_work:"1",
        trace_sha256:await digest(traces[ordinal])}} : {verdict:"holds"}}
  })));
  const relaxation={instance:{bindings:[],scope:{}},unlabeled_untested:0,schema:"model-workbench/fairness-relaxation/v1",source_sha256:rows[0].assessment.source_sha256,
    pin_sha256:null,scenario:"S",property:"P",work_limit:"8",inspection_limit:"5000000",inspection_work:"2",
    rules:["1","2"].map(label=>({label,strength:"weak"})),remaining:"0",check_work:"6",verified_replay_work:"2",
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

test("an exact native selected fairness receipt keeps its pin and evidence row",async()=>{
  const {request,expected} = JSON.parse(await readFile(
    new URL("./fixtures/webmcp-fairness-relaxation.json",import.meta.url),"utf8"));
  const digest=async s=>new Uint8Array(await crypto.subtle.digest("SHA-256",new TextEncoder().encode(s))).toHex();
  async function packet(reply) {
    const raw=JSON.stringify(reply);
    return {raw,presentation_sha256:await digest(raw)};
  }
  const valid=await packet(expected);
  const result=await receiptResult(valid,request);
  assert.deepEqual(result,{status:"compared",report:expected.report,source_sha256:await digest(request.source)});
  await assert.rejects(receiptResult(valid,{...request,instance:request.instance+"\n"}));
  const mutable={...request};
  const reading=receiptResult(valid,mutable);
  Object.assign(mutable,{source:"other",evidence_row:0,instance:undefined});
  assert.deepEqual(await reading,result);
  const unknown=structuredClone(expected);
  unknown.report.relaxation.rows[0].assessment.trigger_coverage.unexpected=true;
  await assert.rejects(receiptResult(await packet(unknown),request));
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
  const mutable = structuredClone(request);
  const reading = receiptResult(valid,mutable);
  mutable.request.classes[0].members.reverse();
  mutable.request.analysis_work_limit = "0";
  assert.equal((await reading).status,"ready");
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

  const large = "9007199254740993";
  const diagnostic = {kind:"input",message:"wrong declaration",span:{start:large,end:large}};
  const error = {decision:{status:"error",diagnostic}};
  assert.equal((await receiptResult(await packet(error),request)).status,"error");
  diagnostic.span.end = "9007199254740992";
  await assert.rejects(receiptResult(await packet(error),request),/Invalid reduction diagnostic span/);
});

test("recording observations require an initial state in the saved path", async () => {
  const path = {initial:[],steps:[]};
  const saved = {source_sha256:"s",completion:"complete",scenario:"S",property:"Path",
    result:{status:"matched",path}};
  const request = {operation:"recording_response",property:"P",grounding:[],work_limit:"0",
    recording_report:JSON.stringify(saved)};
  const report = {kind:"recording_response",source_sha256:"s",recording_report_sha256:"r",scenario:"S",
    path_property:"Path",property:"P",grounding:[],observed_states:1,obligations:[],cutoff:false,
    setup_work:"0",replay_work:"0",observation_work:"0"};
  const digest = () => {throw Error("Unexpected trace digest");};
  assert(await recordingMatches(request,report,"s","r",digest));
  for (const initial of [undefined,null,"[]"]) {
    const recording_report = JSON.stringify({...saved,result:{...saved.result,path:{...path,initial}}});
    assert.equal(await recordingMatches({...request,recording_report},report,"s","r",digest),false);
  }
});

test("recording evidence binds the work allowance and exact recording, model and mapping",async ()=>{
  const digest=async text=>new Uint8Array(await crypto.subtle.digest("SHA-256",new TextEncoder().encode(text))).toHex();
  const request={operation:"check_recording",source:"fixture",mapping:"{}",recording:"[]",
    scenario:"Safe",mapping_kind:"observation",work_limit:"2559"};
  const report={schema:"model-workbench/recording-check/v1",source_sha256:await digest(request.source),
    mapping_sha256:await digest(request.mapping),recording_sha256:await digest(request.recording),
    scenario:"Safe",property:"AtMostOnce",instance:{scope:{},bindings:[]},
    implementation_revision:"r1",mapping_revision:"mapping1",completion:"complete",
    work:"2559",work_limit:"2559",result:{status:"matched",steps:0,path:{initial:[],steps:[]}}};
  const raw=JSON.stringify({ok:true,report});
  const packet={raw,presentation_sha256:await digest(raw)};
  assert.equal((await receiptResult(packet,request)).status,"matched");
  const mutableRequest = {...request};
  const reading = receiptResult(packet, mutableRequest);
  mutableRequest.mapping = "{} ";
  mutableRequest.work_limit = "1";
  assert.equal((await reading).status, "matched");
  for(const change of [{work_limit:"1"},{source:"fixture "},{scenario:"Split"},
      {mapping:"{} "},{recording:"[] "},{mapping_kind:"operation"}]){
    await assert.rejects(receiptResult(packet,{...request,...change}));
  }
  const invalid = JSON.stringify({ok:true,report:{...report,result:{status:"matched"}}});
  await assert.rejects(receiptResult({raw:invalid,presentation_sha256:await digest(invalid)},request));
  const padded = raw.padEnd(65473);
  await assert.rejects(receiptResult({raw:padded,presentation_sha256:await digest(padded)},request,true));
  const changed=JSON.stringify({ok:true,report:{...report,work:"1",work_limit:"1"}});
  await assert.rejects(receiptResult({...packet,raw:changed},{...request,work_limit:"1"}));
});

test("ordinary summaries require a normalized work allowance and preserve zero", () => {
  const request = {operation:"check",scenario:"S",property:"P",
    options:{work_limit:"0",generation:"auto",execution:"auto"}};
  const report = {kind:"check",selection:{model:"M",scenario:"S",property:"P",scope:{},bindings:[]},
    outcome:"cutoff",stats:{work:"0"},engine:"generic",coverage:"labeled",
    execution:{mode:"auto",direct_initialization:false,direct_actions:0}};

  assert.equal(ordinarySummary(report,request).work_limit,"0");
  for (const work_limit of [null,undefined]) {
    const options = {...request.options,work_limit};
    assert.throws(() => ordinarySummary(report,{...request,options}),/Missing ordinary check work allowance/);
  }
});

test("ordinary attachment receipts bind normalized options before yielding",async()=>{
  const digest=async text=>new Uint8Array(await crypto.subtle.digest("SHA-256",new TextEncoder().encode(text))).toHex();
  const request={operation:"check",source:"fixture",scenario:"S",property:"P",include_trace:true,
    options:{work_limit:"0",generation:"auto",execution:"auto"}};
  const report={kind:"check_trace_v1",source_sha256:await digest(request.source),work_limit:"0",generation:"auto",
    selection:{model:"M",scenario:"S",property:"P",scope:{},bindings:[]},
    outcome:"cutoff",expectation:null,engine:"generic",coverage:"labeled",
    stats:{work:"0",structural_work:"0",transition_work:"0",candidates_started:"0",admissible_instances:"0",
      states:"0",named_edges:"0"},
    execution:{mode:"auto",direct_initialization:false,direct_actions:0},trace:null,trace_sha256:null};
  const packet=async result=>{
    const raw=JSON.stringify({ok:true,report:result});
    return {raw,presentation_sha256:await digest(raw)};
  };
  const valid=await packet(report);
  const mutable=structuredClone(request);
  const reading=receiptResult(valid,mutable);
  mutable.options.work_limit="1";
  mutable.include_trace=false;
  assert.equal((await reading).status,"cutoff");
  await assert.rejects(receiptResult(valid,mutable));
  report.selection.scope.Worker = ["first", "second"];
  assert.equal((await receiptResult(await packet(report),request)).status,"cutoff");
  for (const field of ["selection","stats","execution"]) {
    const altered=await packet({...report,[field]:{...report[field],unexpected:true}});
    await assert.rejects(receiptResult(altered,request),/Invalid ordinary attachment receipt/);
  }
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

test("ordinary attachment projections reject malformed records and keep native receipt bytes", async () => {
  const {createHash} = await import("node:crypto");
  const digest = text => createHash("sha256").update(text).digest("hex");
  const selection = {model:"Queue",scenario:"S",property:"P",scope:{},bindings:[]};
  const report = {selection,outcome:"violation",stats:{states:"1"}};
  const envelope = (version,payload) => JSON.stringify({version,sha256:digest(JSON.stringify(payload)),payload});
  for (const payload of [null,[]]) {
    assert.equal(await ordinaryTraceMatches({...report,trace:envelope(1,payload)},"s",digest),false);
  }
  const {ordinaryInstanceMatches} = await stagedModule("tool-ordinary-attachments.js");
  const bindings = [{name:"free",value:true}];
  const payload = {source_sha256:"s",model:"Queue",origin_scenario:"S",instance:{scope:{},bindings}};
  const instance_artifact = envelope(1,payload);
  const validated = [];
  const validate = async bytes => {validated.push(bytes); return true;};
  const trace = witnessBindings => envelope(1,{source_sha256:"s",bindings:witnessBindings});
  assert(await ordinaryInstanceMatches({...report,instance_artifact,trace:trace(bindings)},"s",digest,validate));
  assert.equal(await ordinaryInstanceMatches({...report,instance_artifact,trace:trace([])},"s",digest,validate),false);
  assert.equal(await ordinaryInstanceMatches({...report,instance_artifact:envelope(1,null)},"s",digest,validate),false);
  assert.deepEqual(validated,[instance_artifact,instance_artifact]);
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
        {states:"1",work:"0"},{states:"01"},{states:undefined},{unrecognized:true},{states:"18446744073709551616"},pending?{exhaustive:true}:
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

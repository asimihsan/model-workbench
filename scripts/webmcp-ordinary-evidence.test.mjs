import {stagedModule} from "./staged-web-runtime.mjs";
import assert from "node:assert/strict";
import test from "node:test";

const {receiptResult,ordinarySummary,ordinaryTraceMatches} = await stagedModule("tool-evidence.js", {wire:true});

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
  const prior = Object.getOwnPropertyDescriptor(Object.prototype,"trace");
  Object.defineProperty(Object.prototype,"trace",{configurable:true,writable:true,value:trace([])});
  try {
    assert(await ordinaryInstanceMatches({...report,instance_artifact},"s",digest,validate));
  } finally {
    if (prior) Object.defineProperty(Object.prototype,"trace",prior);
    else assert.equal(Reflect.deleteProperty(Object.prototype,"trace"),true);
  }
  assert.deepEqual(validated,[instance_artifact,instance_artifact,instance_artifact]);
});

import test from "node:test";
import assert from "node:assert/strict";
import {stagedModule} from "./staged-web-runtime.mjs";
const {diagramMatches,lessonWitnessMatches,receiptResult,replayMatches,usesReceipt} = await stagedModule("tool-evidence.js", {wire: true});

test("diagram transport preserves complete steps, closing note and loop grounding", () => {
  const selection = {model:"Queue",scenario:"Idle",property:"Service",scope:{},bindings:[]};
  const lasso = {grounding:[{name:"c",value:{kind:"bool",value:true}}],trigger:0,loop_start:0};
  const trace = JSON.stringify({payload:{...selection,source_sha256:"s",lasso,
    witness:{steps:[{action:"@stutter"}]}}});
  const header = '---\ntitle: "Queue: Service in Idle"\n---\nsequenceDiagram\n';
  const step = "    Note over p0,p1: 1. nothing happens\n";
  const end = "    end\n    Note over p0,p1: replayed Service for c=true\n";
  const prefix = header + "    participant p0 as Environment\n    participant p1 as Queue\n    loop repeats forever from state 0\n";
  const report = {kind:"replay_diagram_v1",source_sha256:"s",trace_sha256:"t",selection,
    work:"3",steps:1,lasso,mermaid:prefix+step+end};
  const accepts = changes => diagramMatches({...report,...changes},trace,"s","t","3");
  for (const note of ["initial", "initial<br/>ready=false"]) {
    const full = {...report,mermaid:report.mermaid.replace("    loop", "    Note over p0,p1: "+note+"\n    loop")};
    assert(diagramMatches(full,trace,"s","t","3","full"));
    assert(!diagramMatches(full,trace,"s","t","3","explained"));
    assert(!diagramMatches(report,trace,"s","t","3","full"));
  }
  assert(accepts({lasso:{...lasso,grounding:[{value:{value:true,kind:"bool"},name:"c"}]}}));
  for (const mermaid of [header, prefix+end, prefix+step, prefix+step+step+end,
    prefix+step.replace("1.","2.")+end]) assert.equal(accepts({mermaid}),false);
  for (const grounding of [undefined,[],[{name:"c",value:{kind:"bool",value:false}}]]) {
    assert.equal(accepts({lasso:{...lasso,grounding}}),false);
  }
});

test("replay identity requires actual witness steps and keeps positional trace support", () => {
  const selection = {model:"Queue",scenario:"Idle",property:"Service",scope:{},bindings:[]};
  const steps = [{action:"leave"}];
  const witness = {initial:[],steps};
  const report = {kind:"replay",trace_sha256:"t",selection,work:"3",witness};
  const payload = {...selection,source_sha256:"s",witness};
  for (const trace of [
    JSON.stringify({payload}),
    JSON.stringify([1,"hash",["s","Queue","Idle","Service",[],[[],steps]]]),
  ]) assert(replayMatches(report,trace,"s","t","3"));

  for (const steps of ["x",{length:1}]) {
    const trace = JSON.stringify({payload:{...payload,witness:{...witness,steps}}});
    assert.equal(replayMatches(report,trace,"s","t","3"),false);
  }
});

test("lesson witness binding requires the same named trace and actual assignment", () => {
  const bindings = [{name:"choice",value:{kind:"bool",value:true}}];
  const selection = {model:"Queue",scenario:"S",property:"P",scope:{},bindings:[]};
  const witness = {initial:[],steps:[{action:"leave"}]};
  const instance = {scope:{},bindings};
  const check = {selection,instance,evidence:{witness}};
  const replay = {selection,instance,witness,lasso:null};
  const payload = {witness,bindings};
  const trace = JSON.stringify({payload});
  assert(lessonWitnessMatches(trace,check,replay));
  for (const raw of [null,{payload:null},{payload:{...payload,bindings:[]}},
    {payload:{...payload,witness:{...witness,steps:[]}}}]) {
    assert.equal(lessonWitnessMatches(JSON.stringify(raw),check,replay),false);
  }
  assert.equal(lessonWitnessMatches(trace,check,{...replay,instance:{...instance,bindings:[]}}),false);
});

test("the closing note can wrap immediately after replayed", () => {
  for (const length of [41,42]) {
    const property = "Q".repeat(length);
    const selection = {model:"Queue",scenario:"Idle",property,scope:{},bindings:[]};
    const trace = JSON.stringify({payload:{...selection,source_sha256:"s",witness:{steps:[]}}});
    const separator = length === 41 ? " " : "<br/>";
    const report = {kind:"replay_diagram_v1",source_sha256:"s",trace_sha256:"t",selection,
      work:"3",steps:0,lasso:null,mermaid:`---\ntitle: "Queue: ${property} in Idle"\n---\nsequenceDiagram\n    participant p0 as Queue\n    Note over p0: replayed${separator}${property}\n`};
    assert(diagramMatches(report,trace,"s","t","3"), String(length));
  }
});

test("the last diagram hop binds both inputs and the displayed bytes", async () => {
  const {createHash} = await import("node:crypto");
  const digest = text => createHash("sha256").update(text).digest("hex");
  const source = "model Queue {}";
  const source_sha256 = digest(source);
  const selection = {model:"Queue",scenario:"Idle",property:"Service",scope:{},bindings:[]};
  const trace = JSON.stringify({payload:{...selection,source_sha256,witness:{steps:[]}}});
  const request = {operation:"replay_diagram",source,trace,work_limit:"3"};
  assert(usesReceipt(request));
  const report = {kind:"replay_diagram_v1",source_sha256,trace_sha256:digest(trace),selection,
    work:"3",steps:0,lasso:null,mermaid:'---\ntitle: "Queue: Service in Idle"\n---\nsequenceDiagram\n    participant p0 as Queue\n    Note over p0: replayed Service\n'};
  const packet = () => {
    const raw = JSON.stringify({ok:true,report});
    return {raw,presentation_sha256:digest(raw)};
  };
  const valid = packet();
  const result = await receiptResult(valid,request);
  assert.deepEqual(result,{status:"replayed_diagram",report,source_sha256});
  const mutableRequest = {...request};
  const reading = receiptResult(valid, mutableRequest);
  Object.assign(mutableRequest, {source:"other",trace:"other",work_limit:"2",detail:"full"});
  assert.deepEqual(await reading,result);
  await assert.rejects(receiptResult(result,request));
  for (const change of [{source:source+" "},{trace:trace+" "},{work_limit:"2"},{detail:"full"}])
    await assert.rejects(receiptResult(valid,{...request,...change}));
  for (const change of [{unexpected:true},{work_limit:undefined},{work_limit:null},{detail:"unrecognized"}])
    await assert.rejects(receiptResult(valid,{...request,...change}), /Invalid diagram receipt request/);
  for (const label of ["WrongClaim","Å","👋"])
    await assert.rejects(receiptResult({...valid,raw:valid.raw.replace("replayed Service","replayed "+label)},request));

  // Structural errors must fail even when the bytes have a matching digest.
  for (const change of [{mermaid:""},{steps:10},{lasso:undefined},{selection:undefined},
      {selection:{...selection,bindings:null}},{selection:{...selection,scenario:42}},
      {selection:{...selection,unexpected:true}},
      {lasso:{trigger:0,loop_start:0,grounding:[]}}]) {
    const raw = JSON.stringify({ok:true,report:{...report,...change}});
    await assert.rejects(receiptResult({raw,presentation_sha256:digest(raw)},request));
  }

  // Count UTF-8 bytes of the public response, including its outer metadata.
  selection.scope.Team = ["Å"];
  const size = Buffer.byteLength(JSON.stringify({status:"replayed_diagram",report,source_sha256}));
  selection.scope.Team[0] += "x".repeat(65536-size);
  assert.equal(Buffer.byteLength(JSON.stringify(await receiptResult(packet(),request))),65536);
  selection.scope.Team[0] += "x";
  assert.deepEqual(await receiptResult(packet(),request),{status:"output_limit"});
});

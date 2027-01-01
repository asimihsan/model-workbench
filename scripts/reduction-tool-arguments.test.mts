import assert from "node:assert/strict";
import test from "node:test";

import {
  inspectReductionInputSchema, inspectReductionRequest, checkReducedSafetyInputSchema, checkReducedSafetyRequest,
} from "./reduction-tools.mjs";
import type {InspectReductionToolArguments} from "./inspect-reduction-tool-arguments.mjs";
const input = {source:" m\n",scenario:"A",property:"P",work_limit:"5000000"} satisfies InspectReductionToolArguments;
const {source,...selection} = input;

test("reduction registration describes the two tools with the same bounded class operands", () => {
  assert.deepEqual(inspectReductionInputSchema,checkReducedSafetyInputSchema);
  assert.deepEqual(inspectReductionInputSchema.required,["source","scenario","property","work_limit"]);
  const classes = inspectReductionInputSchema.properties.classes;
  assert.equal(classes.maxItems,16);
  assert.equal(classes.minItems,0);
  assert.equal(classes.items.additionalProperties,false);
  const members = classes.items.properties.members;
  assert.equal(members.minItems,2);
  assert.equal(members.maxItems,17);
  assert.equal(members.uniqueItems,true);
});

test("reduction forwards ordered operands and keeps omission and explicit zero distinct", () => {
  assert.deepEqual(inspectReductionRequest(input),{operation:"inspect_reduction",source,
    request:{...selection,classes:[]}});
  const classes = [{sort:"Z",members:["y","x"]},{sort:"A",members:["b","c"]}];
  assert.deepEqual(checkReducedSafetyRequest({...input,classes,analysis_work_limit:"0"}),
    {operation:"check_reduced_safety",source,request:{...selection,classes,analysis_work_limit:"0"}});
  for (const boundary of [
    [{sort:"S",members:Array.from({length:17},(_,i)=>"v"+i)}],
    Array.from({length:16},(_,i)=>({sort:"S"+i,members:["x","y"]})),
  ]) {
    const admitted = inspectReductionRequest({...input,classes:boundary});
    assert.ok(admitted);
    assert.deepEqual(admitted.request.classes,boundary);
  }
});

test("reduction refuses over-budget, inherited, duplicate and malformed class arguments", () => {
  for (const patch of [
    {analysis_work_limit:null},{analysis_work_limit:0},{analysis_work_limit:"5000001"},
    {classes:null},{classes:[["S",["x","y"]]]},{classes:Array(1)},
    {classes:[{sort:"S",members:["x","x"]}]},
    {classes:[{sort:"S",members:["x","y"]},{sort:"S",members:["a","b"]}]},
    {classes:[{sort:"S",members:["x","🙂".repeat(16385)]}]},
    {classes:[{sort:"S",members:["x","y"],extra:true}]},
    {classes:[Object.create({sort:"S",members:["x","y"]})]},
    {classes:[{sort:"A",members:Array.from({length:17},(_,i)=>"v"+i)},{sort:"B",members:["x","y"]}]},
    {classes:Array.from({length:17},(_,i)=>({sort:"S"+i,members:["x","y"]}))},
  ]) {
    assert.equal(inspectReductionRequest({...input,...patch}),undefined);
    assert.equal(checkReducedSafetyRequest({...input,...patch}),undefined);
  }
});

test("reduction snapshots each class field before applying relational limits", () => {
  let reads = 0;
  const group = {sort:"A",get members() {return ++reads === 1 ? ["x","y"] : ["x","x"];}};
  const normalized = inspectReductionRequest({...input,classes:[group]});
  assert.ok(normalized);
  assert.deepEqual(normalized.request.classes,[{sort:"A",members:["x","y"]}]);
  assert.equal(reads,1);
});

test("class member lists reject ambiguous lengths and snapshot valid lengths once", () => {
  const withLength = (value: () => unknown) => new Proxy(["x","y","z"],{
    get(target,key,receiver) { return key === "length" ? value() : Reflect.get(target,key,receiver); },
  });
  for (const length of ["2",2.5]) {
    assert.equal(inspectReductionRequest({...input,classes:[{sort:"A",members:withLength(()=>length)}]}),undefined);
  }
  let reads = 0;
  const members = withLength(()=>++reads === 1 ? 2 : 65);
  const normalized = inspectReductionRequest({...input,classes:[{sort:"A",members}]});
  assert.ok(normalized);
  assert.deepEqual(normalized.request.classes,[{sort:"A",members:["x","y"]}]);
  assert.equal(reads,1);
});

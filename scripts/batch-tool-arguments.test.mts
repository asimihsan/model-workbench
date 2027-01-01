import assert from "node:assert/strict";
import test from "node:test";

import {checkAllInputSchema, checkAllRequest, compareScenariosInputSchema, compareScenariosRequest} from "./batch-tools.mjs";
import type {CheckAllToolArguments} from "./check-all-tool-arguments.mjs";
import type {CompareScenariosToolArguments} from "./compare-scenarios-tool-arguments.mjs";
const batch = {source:"m",solver:"auto",work_limit:"1"} satisfies CheckAllToolArguments;
const compare = {...batch,property:"P",scenarios:["Z","A"]} satisfies CompareScenariosToolArguments;

test("batch requests preserve the Worker contract and defaults", () => {
  assert.deepEqual(checkAllInputSchema.required, ["source","solver","work_limit"]);
  assert.deepEqual(compareScenariosInputSchema.required, ["source","property","scenarios","solver","work_limit"]);
  assert.equal(checkAllInputSchema.properties.scenarios.minItems,1);
  assert.equal(compareScenariosInputSchema.properties.scenarios.minItems,2);
  assert.equal(compareScenariosInputSchema.properties.scenarios.uniqueItems,true);
  assert.deepEqual(checkAllRequest(batch), {operation:"check_all",...batch});
  const filtered = {...batch,properties:["P2","P"],scenarios:["Z","A"],share_safety:false};
  assert.deepEqual(checkAllRequest(filtered), {operation:"check_all",...filtered});
  assert.deepEqual(compareScenariosRequest(compare), {operation:"compare_scenarios",...compare});
  const bounded = compareScenariosRequest({...compare,work_limit:"5000000"});
  assert.ok(bounded);
  assert.equal(bounded.work_limit,"5000000");
});

test("lists preserve exact order and reject sparse, oversized and malformed names", () => {
  const names = Array.from({length:32},(_, index)=>`S${31-index}`);
  const admitted = compareScenariosRequest({...compare,scenarios:names});
  assert.ok(admitted);
  assert.deepEqual(admitted.scenarios,names);
  for (const scenarios of [null,undefined,Array(2),["a","a"],["a"," "],["a","\ud800"],["a",0],
    [...names,"extra"],["a","🙂".repeat(16385)]]) {
    assert.equal(checkAllRequest({...batch,scenarios}),undefined);
    assert.equal(compareScenariosRequest({...compare,scenarios}),undefined);
  }
  assert.equal(compareScenariosRequest({...compare,scenarios:["one"]}),undefined);
  for (const invalid of [{properties:null},{share_safety:undefined},{share_safety:"false"},
    {work_limit:"5000001"},{work_limit:1},{solver:3},{property:"P"}]) {
    assert.equal(checkAllRequest({...batch,...invalid}),undefined);
  }
});

test("admission reads own array elements once and never forwards caller arrays", () => {
  let reads = 0;
  const scenarios = ["Z","A"];
  Object.defineProperty(scenarios,0,{get:()=>++reads === 1 ? "Z" : undefined});
  const request = compareScenariosRequest({...compare,scenarios});
  assert.equal(reads,1);
  assert.ok(request);
  assert.deepEqual(request.scenarios,["Z","A"]);
  assert.notEqual(request.scenarios,scenarios);
  const inherited = Object.assign(Object.create({share_safety:false}),batch);
  assert.deepEqual(checkAllRequest(inherited),{operation:"check_all",...batch});
});

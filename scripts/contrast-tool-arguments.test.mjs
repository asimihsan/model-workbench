import assert from "node:assert/strict";
import {pathToFileURL} from "node:url";
import test from "node:test";

const path = process.env.WORKBENCH_CONTRAST_TOOL;
assert.ok(path,"run contracts:stage-tool-arguments to stage contrast input");
const {contrastInputSchema,contrastRequest} = await import(pathToFileURL(path).href);
const base = {source:"m",mode:"behavior",baseline:"A",alternative:"B",property:"P",work_limit:"0"};

test("the registered integer range and exact input options project to the wire", () => {
  const {properties,required} = contrastInputSchema;
  assert.deepEqual(required,Object.keys(base));
  assert.equal(properties.state.type,"integer");
  assert.equal(properties.state.minimum,0);
  assert.equal(properties.state.maximum,4294967295);
  assert.equal(properties.observables.maxItems,16);
  assert.deepEqual(contrastRequest(base),{operation:"contrast",...base});
  for (const state of [0,4294967295]) {
    const input = {...base,baseline_trace:' { "trace": true }\n',state,observables:["z","a"]};
    assert.deepEqual(contrastRequest(input),{operation:"contrast",...input});
  }
  const pinned = {...base,mode:"fairness",instance:' { "artifact": true }\n'};
  assert.deepEqual(contrastRequest(pinned),{operation:"contrast",...pinned});
});

test("contrast fails closed for invalid ranges, explicit null and disallowed observables", () => {
  for (const invalid of [
    {state:null},{state:undefined},{state:-1},{state:4294967296},{state:1.5},{state:"0"},
    {mode:"fairness",observables:["a"]},{observables:["a","a"]},{observables:Array(1)},
    {observables:Array.from({length:17},(_, i)=>`v${i}`)},
    {baseline_trace:"🙂".repeat(262145)},{instance:null},{work_limit:"5000001"},
  ]) assert.equal(contrastRequest({...base,...invalid}),undefined);
});

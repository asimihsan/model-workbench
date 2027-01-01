import assert from "node:assert/strict";
import test from "node:test";

import {
  continuationChoicesInputSchema, continuationChoicesRequest, continuationCheckInputSchema, continuationCheckRequest,
} from "./continuation-tools.mjs";
import type {ContinuationChoicesToolArguments} from "./continuation-choices-tool-arguments.mjs";
import type {ContinuationRequest} from "./continuation-request.mjs";

type SelectedStep = Extract<ContinuationRequest["command"], {kind: "check"}>["selected"];

const branch = {source:"m",scenario:"A",property:"P",through:4294967295,work_limit:"0",
  instance:" { \"pin\": true }\n",trace:" { \"trace\": true }\n"} satisfies Omit<ContinuationChoicesToolArguments, "limit">;
const step = {destination:[{name:"v",value:{kind:"nat",value:4294967295}}],action:"go 🙂",arguments:[]} satisfies SelectedStep;

test("registration uses generated fields and distinguishes tool and engine limits", () => {
  assert.deepEqual([...continuationChoicesInputSchema.required].sort(),[...Object.keys(branch),"limit"].sort());
  assert.deepEqual([...continuationCheckInputSchema.required].sort(),[...Object.keys(branch),"selected"].sort());
  assert.equal(continuationChoicesInputSchema.properties.limit.minimum,1);
  assert.equal(continuationChoicesInputSchema.properties.limit.maximum,64);
  assert.equal(continuationChoicesInputSchema.properties.through.maximum,4294967295);
  assert.equal(continuationCheckInputSchema.properties.selected.maxLength,65536);
  assert.deepEqual(continuationChoicesRequest({...branch,limit:64}),
    {...branch,operation:"continuation",command:{kind:"choices",limit:64}});
  assert.deepEqual(continuationCheckRequest({...branch,selected:JSON.stringify(step)}),
    {...branch,operation:"continuation",command:{kind:"check",selected:step}});
  const escaped = {...step,action:"literal \\ud800 and emoji 🙂"};
  assert.deepEqual(continuationCheckRequest({...branch,selected:JSON.stringify(escaped)}),
    {...branch,operation:"continuation",command:{kind:"check",selected:escaped}});
});

test("admission rejects missing, out of bound, ambiguous and malformed continuation arguments", () => {
  for (const invalid of [
    {...branch,limit:0},{...branch,limit:65},{...branch,limit:"1"},{...branch,limit:1,through:4294967296},
    {...branch,limit:1,trace:"🙂".repeat(262145)},{...branch,limit:1,instance:null},
    {...branch,limit:1,work_limit:"5000001"},{...branch,limit:1,extra:true},
  ]) {
    assert.equal(continuationChoicesRequest(invalid),undefined);
  }
  for (const selected of [
    null,step,JSON.stringify(step,null,2),'{"action":"go","arguments":[],"destination":[],"action":"go"}',
    '{"action":"\\u0067o","arguments":[],"destination":[]}',
    String.raw`{"action":"\ud800","arguments":[],"destination":[]}`,
    String.raw`{"action":"go","arguments":[],"destination":[{"name":"v","value":{"kind":"atom","value":{"sort":"A","name":"\udfff"}}}]}`,
    '{"action":"go","arguments":[1],"destination":[]}',
    '{"action":"go","arguments":[],"destination":[{"name":"v","value":{"kind":"nat","value":4294967296}}]}',
    '{"action":"go","arguments":[],"destination":[{"name":"v","value":{"kind":"nat","value":-0}}]}',
  ]) {
    assert.equal(continuationCheckRequest({...branch,selected}),undefined);
  }
});

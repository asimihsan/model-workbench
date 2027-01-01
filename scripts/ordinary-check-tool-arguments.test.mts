import assert from "node:assert/strict";
import test from "node:test";

import {ordinaryCheckInputSchema, ordinaryCheckRequest} from "./ordinary-check-tool.mjs";
import type {OrdinaryCheckToolArguments} from "./ordinary-check-tool-arguments.mjs";
const query: OrdinaryCheckToolArguments = {source:"m", scenario:"S", property:"P", work_limit:"0"};

test("ordinary check registers the tool fields and projects solver options", () => {
  const {properties,required,additionalProperties} = ordinaryCheckInputSchema;
  assert.deepEqual(required, Object.keys(query));
  assert.equal(additionalProperties, false);
  assert.deepEqual(properties.generation.enum, ["auto","generic","structured","projected"]);
  assert.deepEqual(properties.execution.enum, ["auto","enumerate"]);
  assert.equal(properties.canonical_keys.uniqueItems, true);
  const {work_limit, ...fields} = query;
  assert.deepEqual(ordinaryCheckRequest(query), {
    operation:"check", ...fields, options:{work_limit, generation:"auto", execution:"auto"},
  });
  assert.deepEqual(ordinaryCheckRequest({...query, generation:"structured", execution:"enumerate",
    canonical_keys:["Z","A"], include_trace:true, include_instance:false}), {
    operation:"check", ...fields, include_trace:true, include_instance:false,
    options:{work_limit, generation:"structured", execution:"enumerate", symmetry:{keys:["Z","A"]}},
  });
});

test("ordinary check rejects malformed and excessive tool operands", () => {
  const keys = Array.from({length:32}, (_, index) => `row${31-index}`);
  const admitted = ordinaryCheckRequest({...query, canonical_keys:keys});
  assert.ok(admitted?.options?.symmetry);
  assert.deepEqual(admitted.options.symmetry.keys, keys);
  for (const invalid of [
    {generation:null},{generation:"pinned"},{execution:false},{include_trace:null},
    {include_instance:"true"},{work_limit:"5000001"},{source:"\ud800"},
    {canonical_keys:null},{canonical_keys:"A"},{canonical_keys:[]},
    {canonical_keys:Array(1)},{canonical_keys:[0]},{canonical_keys:["A","A"]},
    {canonical_keys:[" "]},{canonical_keys:[...keys, "extra"]},
    {canonical_keys:["🙂".repeat(16_385)]},{options:{}},
  ]) assert.equal(ordinaryCheckRequest({...query,...invalid}), undefined);
});

test("supplying undefined differs from omitting an optional ordinary check field", () => {
  for (const key of ["generation","execution","include_trace","include_instance"]) {
    assert.equal(ordinaryCheckRequest({...query,[key]:undefined}), undefined, key);
  }
});

test("ordinary admission snapshots each supplied field and key once", () => {
  let fieldReads = 0;
  let keyReads = 0;
  const keys = ["A","B"];
  Object.defineProperty(keys, 0, {get:() => ++keyReads === 1 ? "Z" : null});
  const translated = ordinaryCheckRequest({
    ...query, get canonical_keys() { return ++fieldReads === 1 ? keys : null; },
  });
  assert.ok(translated?.options?.symmetry);
  assert.deepEqual(translated.options.symmetry.keys, ["Z","B"]);
  assert.equal(fieldReads, 1);
  assert.equal(keyReads, 1);
});

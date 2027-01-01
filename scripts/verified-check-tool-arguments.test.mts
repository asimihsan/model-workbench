import assert from "node:assert/strict";
import test from "node:test";

import {verifiedCheckInputSchema, verifiedCheckRequest} from "./verified-check-tool.mjs";
import type {VerifiedCheckToolArguments} from "./verified-check-tool-arguments.mjs";
const query = {source:"m", scenario:"S", property:"P", solver:"auto", work_limit:"0"} satisfies VerifiedCheckToolArguments;

test("verified check registration and request share the bounded tool arguments", () => {
  assert.equal(verifiedCheckInputSchema.additionalProperties, false);
  assert.deepEqual(verifiedCheckInputSchema.required, Object.keys(query));
  assert.deepEqual(Object.keys(verifiedCheckInputSchema.properties).sort(), [...Object.keys(query), "instance"].sort());
  const work = new RegExp(verifiedCheckInputSchema.properties.work_limit.pattern);
  for (const value of ["0","999999","4000000","5000000","5000001","025","+25","25\n","-1"," 0"]) {
    const valid = ["0","999999","4000000","5000000"].includes(value);
    assert.equal(work.test(value), valid, value);
    assert.equal(Boolean(verifiedCheckRequest({...query, work_limit:value})), valid, value);
  }
  const {work_limit, ...fields} = query;
  assert.deepEqual(verifiedCheckRequest(query), {operation:"check_verified", ...fields, options:{work_limit}});
  const instance = '{"x": [ 1, 2 ]}\n';
  assert.deepEqual(verifiedCheckRequest({...query, instance}),
    {operation:"check_verified", ...fields, instance, options:{work_limit}});
});

test("verified check rejects missing, inherited, null, malformed and opaque arguments", () => {
  for (const [key, value] of Object.entries(query)) {
    const incomplete = Object.fromEntries(Object.entries(query).filter(([name]) => name !== key));
    assert.equal(verifiedCheckRequest(incomplete), undefined);
    assert.equal(verifiedCheckRequest(Object.assign(Object.create({[key]: value}), incomplete)), undefined);
  }
  for (const invalid of [
    {solver:0},{solver:["auto"]},{solver:"unknown"},{work_limit:0},{options:{}},
    {instance:{}},{instance:null},{instance:undefined},{source:"\uFEFF"},{property:""},
  ]) {
    assert.equal(verifiedCheckRequest({...query,...invalid}), undefined);
  }
  assert.equal(verifiedCheckRequest([query]), undefined);
});

test("bounded fields enforce exact UTF-8 lengths after taking one snapshot", () => {
  for (const field of ["source","scenario","property","instance"] as const) {
    const cap = verifiedCheckInputSchema.properties[field].maxLength;
    const text = "🙂".repeat(cap / 4);
    const admitted = verifiedCheckRequest({...query,[field]:text});
    assert.ok(admitted);
    assert.equal(admitted[field], text);
    assert.equal(verifiedCheckRequest({...query,[field]:text+"x"}), undefined);
    assert.equal(verifiedCheckRequest({...query,[field]:"\ud800"}), undefined);
  }
  let reads = 0;
  const input = verifiedCheckRequest({...query, get instance() { return ++reads === 1 ? "{}" : null; }});
  assert.ok(input);
  assert.equal(input.instance, "{}");
  assert.equal(reads, 1);
});


test("ambient prototype properties cannot supply an omitted configuration", () => {
  const prior = Object.getOwnPropertyDescriptor(Object.prototype, "instance");
  Object.defineProperty(Object.prototype, "instance", {configurable:true, value:"{}"});
  try {
    const request = verifiedCheckRequest(query);
    assert.ok(request);
    assert.equal(Object.hasOwn(request, "instance"), false);
  } finally {
    if (prior) Object.defineProperty(Object.prototype, "instance", prior);
    else assert.equal(Reflect.deleteProperty(Object.prototype, "instance"), true);
  }
});

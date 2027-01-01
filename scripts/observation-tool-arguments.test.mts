import assert from "node:assert/strict";
import test from "node:test";

import {
  inspectPropertyInputSchema, invariantCoverageInputSchema, pendingCoverageInputSchema, observationRequest,
} from "./observation-tools.mjs";
import type {InspectPropertyToolArguments} from "./inspect-property-tool-arguments.mjs";
const operations = ["inspect_property","invariant_coverage","pending_coverage"] as const;
const input = {source:" m\n",scenario:"A",property:"P",work_limit:"5000000"} satisfies InspectPropertyToolArguments;

test("the three observation registrations share fields and preserve their operation identity", () => {
  for (const schema of [inspectPropertyInputSchema,invariantCoverageInputSchema,pendingCoverageInputSchema]) {
    assert.deepEqual(schema,inspectPropertyInputSchema);
    assert.deepEqual(schema.required,["source","scenario","property","work_limit"]);
    assert.equal(schema.additionalProperties,false);
  }
  for (const operation of operations) {
    assert.deepEqual(observationRequest(operation,input),{operation,...input});
  }
});

test("all observation adapters enforce exact text, work and own-field bounds", () => {
  for (const operation of operations) {
    for (const invalid of [
      {...input,source:"🙂".repeat(65537)},
      {...input,scenario:"　"},
      {...input,property:"é".repeat(32769)},
      {...input,work_limit:"5000001"},
      {...input,work_limit:0},
      {...input,operation},
      {...input,property:undefined},
      Object.create(input),
    ]) {
      assert.equal(observationRequest(operation,invalid),undefined);
    }
  }
  let reads = 0;
  const captured = observationRequest("inspect_property",{...input,get scenario() {
    return ++reads === 1 ? "A" : "B";
  }});
  assert.deepEqual(captured,{operation:"inspect_property",...input});
  assert.equal(reads,1);
});

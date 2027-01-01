import assert from "node:assert/strict";
import test from "node:test";

import {
  compareFairnessInputSchema, compareFairnessRequest, inspectFairnessInputSchema,
  inspectFairnessRequest, relaxFairnessInputSchema, relaxFairnessRequest,
} from "./fairness-tools.mjs";
import type {CompareFairnessToolArguments} from "./compare-fairness-tool-arguments.mjs";
import type {InspectFairnessToolArguments} from "./inspect-fairness-tool-arguments.mjs";

const common = {source:"m",property:"P",work_limit:"5000000"};
const probe = {...common,scenarios:["z","a"]} satisfies CompareFairnessToolArguments;
const one = {...common,scenario:"z"} satisfies InspectFairnessToolArguments;

test("generated fairness tool schemas expose bounded scalars and ordered coordinates", () => {
  assert.deepEqual(inspectFairnessInputSchema.required,["source","scenario","property","work_limit"]);
  assert.deepEqual(relaxFairnessInputSchema.required,inspectFairnessInputSchema.required);
  const ordinal = relaxFairnessInputSchema.properties.evidence_row;
  assert.equal(ordinal.minimum,0);
  assert.equal(ordinal.maximum,63);
  const {scenarios,coordinates} = compareFairnessInputSchema.properties;
  assert.equal(scenarios.maxItems,64);
  assert.equal(Object.hasOwn(scenarios,"uniqueItems"),false);
  assert.equal(coordinates.uniqueItems,true);
  assert.equal(coordinates.items.maxItems,64);
  assert.equal(coordinates.items.items.maximum,255);
});

test("fairness normalization preserves default omission, flags, ordering and exact artifact bytes", () => {
  const pin = ' { "bound": true }\n';
  assert.deepEqual(inspectFairnessRequest({...one,instance:pin}),{operation:"inspect_fairness",...one,instance:pin});
  assert.deepEqual(relaxFairnessRequest({...one,instance:pin,evidence_row:0}),
    {operation:"relax_fairness",...one,instance:pin,evidence_row:0});
  const repeated = {...probe,scenarios:["z","z"]};
  assert.deepEqual(compareFairnessRequest(repeated),{operation:"compare_fairness",...repeated});
  const vectors = {...probe,coordinates:[[255,0],[0,255]],reuse_graph:false};
  assert.deepEqual(compareFairnessRequest(vectors),{operation:"compare_fairness",...vectors});
  const noAxes = {...probe,scenarios:["z"],coordinates:[[]]};
  assert.deepEqual(compareFairnessRequest(noAxes),{operation:"compare_fairness",...noAxes});
});

test("fairness rejects shape and budget drift before a Worker starts", () => {
  for (const invalid of [null,undefined,64,"0"]) {
    assert.equal(relaxFairnessRequest({...one,evidence_row:invalid}),undefined);
  }
  for (const invalid of [null,undefined," ".repeat(20),"é".repeat(524289),String.fromCharCode(0xd800)]) {
    assert.equal(inspectFairnessRequest({...one,instance:invalid}),undefined);
  }
  for (const invalid of [
    {...probe,coordinates:[[0]]},
    {...probe,coordinates:[[0],[0]]},
    {...probe,coordinates:[[0],[0,1]]},
    {...probe,coordinates:[[256],[0]]},
    {...probe,coordinates:[[0],Array(1)]},
    {...probe,coordinates:Array(2)},
    {...probe,coordinates:null},
    {...probe,coordinates:[[0],[1]],scenarios:["z","z"]},
    {...probe,scenarios:Array(65).fill("z")},
    {...probe,reuse_graph:null},
  ]) {
    assert.equal(compareFairnessRequest(invalid),undefined);
  }
});

test("coordinate arguments are snapshotted before validation", () => {
  const axes = [255];
  let reads = 0;
  Object.defineProperty(axes,"0",{get(){ return ++reads === 1 ? 255 : 256; }});
  const normalized = compareFairnessRequest({...probe,coordinates:[axes,[0]]});
  assert.ok(normalized?.operation === "compare_fairness");
  assert.deepEqual(normalized.coordinates,[[255],[0]]);
  assert.equal(reads,1);
});

test("coordinate dimensions are read once and use the same bound as copying", () => {
  let reads = 0;
  const vector = new Proxy([255],{
    get(target,key,receiver) {
      return key === "length" ? (++reads === 1 ? 1 : 0) : Reflect.get(target,key,receiver);
    },
  });
  const normalized = compareFairnessRequest({...probe,scenarios:["z"],coordinates:[vector]});
  assert.ok(normalized?.operation === "compare_fairness");
  assert.deepEqual(normalized.coordinates,[[255]]);
  assert.equal(reads,1);
});

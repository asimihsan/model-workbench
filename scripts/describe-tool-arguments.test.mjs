import assert from "node:assert/strict";
import {pathToFileURL} from "node:url";
import test from "node:test";

const path = process.env.WORKBENCH_DESCRIBE_TOOL;
assert.ok(path, "run contracts:stage-tool-arguments to stage the Describe tool");
const {describeInputSchema,describeRequest} = await import(pathToFileURL(path).href);

test("Describe registration and admission share the same tool fields", () => {
  const {properties,required,additionalProperties} = describeInputSchema;
  assert.equal(additionalProperties,false);
  assert.deepEqual(required,["source"]);
  assert.deepEqual(Object.keys(properties).sort(), [
    "include_action_locations","include_fairness_groups","include_reduction_choices","source",
  ]);
  assert.deepEqual(describeRequest({source:"m"}), {operation:"describe",source:"m",include_variables:true});
  for (const flag of Object.keys(properties).filter(key => key !== "source")) {
    for (const value of [true,false]) {
      assert.deepEqual(describeRequest({source:"m",[flag]:value}),
        {operation:"describe",source:"m",[flag]:value,include_variables:true});
    }
    for (const invalid of [null,undefined,0,"false"]) {
      assert.equal(describeRequest({source:"m",[flag]:invalid}),undefined);
    }
  }
  assert.equal(describeRequest({source:"m",include_variables:true}),undefined);
  assert.equal(describeRequest(Object.create({source:"m"})),undefined);
  assert.equal(describeRequest(["m"]),undefined);
});

test("Describe source admission checks Unicode scalars and the UTF-8 budget", () => {
  const cap = describeInputSchema.properties.source.maxLength;
  assert.equal(cap,262144);
  const bound = "🙂".repeat(cap / 4);
  assert.equal(describeRequest({source:bound}).source,bound);
  assert.equal(describeRequest({source:bound+"x"}),undefined);
  assert.equal(describeRequest({source:"\uD800"}),undefined);
  assert.equal(describeRequest({source:"\uDC00"}),undefined);
  assert.equal(describeRequest({source:"\uFEFF \u00A0"}),undefined);
  assert.equal(describeRequest({source:"\u0085"}).source,"\u0085");
});

test("oversize source is rejected before the scalar scan and accepted arguments are read once", () => {
  const encode = TextEncoder.prototype.encode;
  const charCodeAt = String.prototype.charCodeAt;
  let encodings = 0;
  let scalarReads = 0;
  try {
    TextEncoder.prototype.encode = function (source) {
      encodings++;
      return encode.call(this,source);
    };
    String.prototype.charCodeAt = function (index) {
      scalarReads++;
      return charCodeAt.call(this,index);
    };
    assert.equal(describeRequest({source:"x".repeat(1048576)}),undefined);
  } finally {
    TextEncoder.prototype.encode = encode;
    String.prototype.charCodeAt = charCodeAt;
  }
  assert.equal(encodings,0);
  assert.equal(scalarReads,0);

  let sourceReads = 0;
  let flagReads = 0;
  const input = describeRequest({
    get source() { return ++sourceReads === 1 ? "m" : null; },
    get include_fairness_groups() { return ++flagReads === 1 ? false : null; },
  });
  assert.deepEqual(input,{operation:"describe",source:"m",include_fairness_groups:false,include_variables:true});
  assert.equal(sourceReads,1);
  assert.equal(flagReads,1);
});

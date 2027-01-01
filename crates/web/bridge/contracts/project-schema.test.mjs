import assert from "node:assert/strict";
import test from "node:test";
import {projectSchema, strictCompiler} from "./project-schema.mjs";

const draft = "https://json-schema.org/draft/2020-12/schema";
const schema = keywords => ({$schema: draft, ...keywords});
const options = {target: "wasm32"};
const project = (root, rewrites) => projectSchema(schema(root), {...options, rewrites});

test("producer widths intersect existing bounds and preserve null", () => {
  const validate = strictCompiler().compile(project({
    type: ["integer", "null"], format: "uint", minimum: 1,
  }));
  for (const [value, expected] of [[null, true], [0, false], [1, true], [4294967295, true], [4294967296, false]]) {
    assert.equal(validate(value), expected);
  }
  assert.equal(project({type: "integer", format: "uint8", maximum: 63}).maximum, 63);
  assert.throws(() => projectSchema(schema({type: "integer"}), {}), /explicit wasm32/);
});

test("string registration lengths remain bounded and count Unicode scalars", () => {
  const validate = strictCompiler().compile(project({type:"string",minLength:1,maxLength:2}));
  assert.equal(validate(""),false);
  assert.equal(validate("🙂"),true);
  assert.equal(validate("🙂🙂"),true);
  assert.equal(validate("🙂🙂🙂"),false);
  assert.throws(() => project({type:"string",maxLength:-1}), /invalid string maxLength/);
  assert.throws(() => project({type:"object",minLength:1}), /invalid string minLength/);
  assert.throws(() => project({type:"string",minLength:2,maxLength:1}), /empty string length range/);
});

test("explicit string arrays preserve uniqueness without widening element types", () => {
  const validate = strictCompiler().compile(project({
    type:"array", items:{type:"string"}, minItems:1, maxItems:2, uniqueItems:true,
  }));
  for (const [value, accepted] of [[["A","B"],true], [["A","A"],false], [["A",1],false], [[],false]]) {
    assert.equal(validate(value), accepted);
  }
  assert.throws(() => project({type:"string", uniqueItems:true}), /uniqueItems requires an array/);
  assert.throws(() => project({type:"array", uniqueItems:"true"}), /uniqueItems requires an array/);
});

test("approved conditions retain keyword applicability to other instance types", () => {
  const root = project({not: {required: ["result"]}}, {"/not": ["required", "object"]});
  const validate = strictCompiler().compile(root);
  for (const [value, expected] of [[0, false], [{}, true], [{result: null}, false]]) {
    assert.equal(validate(value), expected);
  }
  const original = {type: "object", properties: {properties: {type: "array", items: {type: "string"}}}};
  assert.deepEqual(project(original), schema(original));
});

test("unsupported formats, vocabularies and unreviewed scope fail closed", () => {
  assert.throws(() => project({type: "integer", format: "uint64"}), /uint64/);
  assert.throws(() => project({type: "integer", maximum: Number.MAX_SAFE_INTEGER + 1}), /unsafe numeric maximum/);
  assert.throws(() => project({type: ["integer", "null"], minimum: 0}), /explicit safe bounds/);
  assert.throws(() => project({type: "number", minimum: 0, maximum: 1}), /floating-point/);
  assert.throws(() => project({const: 9007199254740992}), /unsafe numeric literal in const/);
  assert.throws(() => project({enum: [{value: [9007199254740992]}]}), /unsafe numeric literal in enum/);
  assert.throws(() => project({"x-cel-validations": [{rule: "false"}]}), /unsupported schema keyword/);
  assert.throws(() => project({$vocabulary: {"https://example.invalid/custom": true}}), /unsupported schema keyword/);
  assert.throws(() => project({$ref: "https://example.invalid/schema"}), /local definition/);
  assert.throws(() => strictCompiler().compile(project({$ref: "#/$defs/Unknown"})), /Unknown/);
  assert.throws(() => project({prefixItems: [true], items: {type: "string"}}, {"": ["array"]}),
    /cannot be scoped independently/);
  assert.throws(() => project({additionalProperties: false, required: ["x"]}, {"": ["required", "object"]}),
    /changes evaluated/);
  assert.throws(() => project({required: ["x"]}, {"": ["required", "array", "object"]}), /malformed conditional/);
  assert.throws(() => project({type: "string"}, {"/unknown": ["object"]}), /unused rewrite/);
});

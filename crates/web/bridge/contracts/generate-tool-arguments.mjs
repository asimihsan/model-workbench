import assert from "node:assert/strict";
import {readFile, writeFile} from "node:fs/promises";
import {join} from "node:path";
import standalone from "ajv/dist/standalone/index.js";
import {compile} from "json-schema-to-typescript";
import {projectSchema, strictCompiler} from "./project-schema.mjs";

const [output, ...extra] = process.argv.slice(2);
assert.ok(output && !extra.length, "Usage: generate-tool-arguments.mjs OUTPUT_DIRECTORY");

async function schema(name) {
  const value = JSON.parse(await readFile(join(output, `${name}.json`), "utf8"));
  if (name === "describe-request") {
    assert.ok(Array.isArray(value["x-workbench-presentation-flags"]));
    delete value["x-workbench-presentation-flags"];
  }
  if (name === "check-request") {
    assert.ok(value["x-workbench-presentation-policy"]?.check_verified === true);
    delete value["x-workbench-presentation-policy"];
  }
  if (name === "continuation-request") {
    assert.equal(typeof value["x-workbench-presentation-policy"]?.continuation, "boolean");
    delete value["x-workbench-presentation-policy"];
  }
  if (name === "contrast-request") {
    assert.equal(typeof value["x-workbench-presentation-policy"]?.contrast, "boolean");
    delete value["x-workbench-presentation-policy"];
  }
  if (name === "fairness-request") {
    assert.deepEqual(Object.keys(value["x-workbench-presentation-policy"] ?? {}).sort(),
      ["compare_fairness", "inspect_fairness", "relax_fairness"]);
    delete value["x-workbench-presentation-policy"];
  }
  if (name === "replay-request") {
    assert.deepEqual(value["x-workbench-presentation-policy"]?.replay, ["explain_fairness"]);
    delete value["x-workbench-presentation-policy"];
  }
  if (name === "observation-request") {
    assert.deepEqual(Object.keys(value["x-workbench-presentation-policy"] ?? {}).sort(),
      ["inspect_property", "invariant_coverage", "pending_coverage"]);
    delete value["x-workbench-presentation-policy"];
  }
  if (name === "recording-request") {
    assert.deepEqual(Object.keys(value["x-workbench-presentation-policy"] ?? {}).sort(),
      ["check_recording", "recording_continuation", "recording_response"]);
    delete value["x-workbench-presentation-policy"];
  }
  if (name === "reduction-request") {
    assert.deepEqual(Object.keys(value["x-workbench-presentation-policy"] ?? {}).sort(),
      ["check_reduced_safety", "inspect_reduction"]);
    delete value["x-workbench-presentation-policy"];
  }
  if (name === "inspect-reduction-tool-arguments" || name === "check-reduced-safety-tool-arguments") {
    const maxSwaps = value["x-workbench-max-reduction-swaps"];
    assert.ok(Number.isSafeInteger(maxSwaps) && maxSwaps > 0);
    delete value["x-workbench-max-reduction-swaps"];
    await writeFile(join(output, name.replace("-tool-arguments", "-policy.mts")),
      `export const maxSwaps = ${maxSwaps};
`, {flag:"wx"});
  }
  return projectSchema(value, {target: "wasm32"});
}

async function types(name, type, definition) {
  definition.title = type;
  await writeFile(join(output, `${name}.d.mts`),
    await compile(definition, type, {$refOptions: {resolve: {external: false}}}), {flag: "wx"});
}

const name = "describe-tool-arguments";
const definition = await schema(name);
await types(name, "DescribeToolArguments", definition);
await types("describe-request", "DescribeRequest", await schema("describe-request"));

const schemaKeywords = new Set(["type", "description", "minLength", "maxLength"]);
const {type, properties, required, additionalProperties} = definition;
assert.equal(type, "object");
assert.equal(additionalProperties, false);
assert.ok(Array.isArray(required) && required.every(key => Object.hasOwn(properties,key)));
for (const [key, property] of Object.entries(properties)) {
  assert.ok(Object.keys(property).every(keyword => schemaKeywords.has(keyword)),
    `Describe registration cannot represent ${key}`);
  assert.ok(["boolean", "string"].includes(property.type));
}
assert.deepEqual(definition.required, ["source"]);
assert.ok(Number.isSafeInteger(properties.source.maxLength));
const flags = Object.keys(properties).filter(key => key !== "source");
await writeFile(join(output, "describe-registration.mts"),
  'import type {DescribeToolArguments} from "./describe-tool-arguments.mjs";\n' +
  'import type {DescribeRequest} from "./describe-request.mjs";\n' +
  `export const describeInputSchema = ${JSON.stringify({type,properties,required,additionalProperties})};\n` +
  `export const describeFlags = ${JSON.stringify(flags)} as const satisfies readonly (Exclude<keyof DescribeToolArguments,"source"> & keyof DescribeRequest)[];\n`,
  {flag: "wx"});

// The description advertises string lengths in characters. Admission enforces
// the stricter UTF-8 byte budget and a nonblank source in the tool adapter.
await standaloneTool("describe", name, "DescribeToolArguments", definition, [["source"]]);

const scalarKeywords = new Set([...schemaKeywords, "enum", "pattern", "minimum", "maximum"]);
const arrayKeywords = new Set(["type", "description", "items", "minItems", "maxItems", "uniqueItems"]);

await types("check-request", "CheckRequest", await schema("check-request"));
await types("replay-request", "ReplayRequest", await schema("replay-request"));
await types("contrast-request", "ContrastRequest", await schema("contrast-request"));
await types("fairness-request", "FairnessRequest", await schema("fairness-request"));
const continuation = await schema("continuation-request");
await types("continuation-request", "ContinuationRequest", continuation);
await standaloneTool("continuation-request", "continuation-request", "ContinuationRequest", continuation, []);

await types("reduction-request", "ReductionRequest", await schema("reduction-request"));
await types("observation-request", "ObservationRequest", await schema("observation-request"));
const recording = await schema("recording-request");
await types("recording-request", "RecordingRequest", recording);
await standaloneTool("recording-request", "recording-request", "RecordingRequest", recording, []);

for (const [tool, type] of [
  ["verified-check", "VerifiedCheckToolArguments"],
  ["ordinary-check", "OrdinaryCheckToolArguments"],
  ["replay", "ReplayToolArguments"],
  ["replay-diagram", "ReplayDiagramToolArguments"],
  ["shorten-loop", "ShortenLoopToolArguments"],
  ["check-all", "CheckAllToolArguments"],
  ["compare-scenarios", "CompareScenariosToolArguments"],
  ["contrast", "ContrastToolArguments"],
  ["inspect-reduction", "InspectReductionToolArguments"],
  ["check-reduced-safety", "CheckReducedSafetyToolArguments"],
  ["inspect-property", "InspectPropertyToolArguments"],
  ["invariant-coverage", "InvariantCoverageToolArguments"],
  ["pending-coverage", "PendingCoverageToolArguments"],
  ["check-recording", "CheckRecordingToolArguments"],
  ["recording-response", "RecordingResponseToolArguments"],
  ["recording-continuation", "RecordingContinuationToolArguments"],
  ["resolve-bundle", "ResolveBundleToolArguments"],
  ["continuation-choices", "ContinuationChoicesToolArguments"],
  ["continuation-check", "ContinuationCheckToolArguments"],
  ["compare-fairness", "CompareFairnessToolArguments"],
  ["inspect-fairness", "InspectFairnessToolArguments"],
  ["relax-fairness", "RelaxFairnessToolArguments"],
]) {
  const root = `${tool}-tool-arguments`;
  const schemaDefinition = await schema(root);
  await types(root, type, schemaDefinition);
  const registration = registrationFor(tool, schemaDefinition);
  await writeFile(join(output, `${tool}-registration.mts`),
    `export const inputSchema = ${JSON.stringify(registration.inputSchema)};\n` +
    `export const textLimits = ${JSON.stringify(registration.textLimits)};\n`,
    {flag: "wx"});
  await standaloneTool(tool, root, type, schemaDefinition, registration.boundedText);
}


function registrationFor(tool, definition) {
  const {type, properties, required, additionalProperties} = definition;
  assert.equal(type, "object");
  assert.equal(additionalProperties, false);
  assert.ok(Array.isArray(required) && required.every(key => Object.hasOwn(properties,key)));
  const fields = Object.fromEntries(Object.entries(properties).map(([key, property]) =>
    [key, property.oneOf ? stringChoices(property) : property]));
  const textLimits = {};
  const boundedText = [];
  for (const [key, field] of Object.entries(fields)) {
    if (field.type === "array") {
      assert.ok(Object.keys(field).every(keyword => arrayKeywords.has(keyword)),
        `${tool} registration cannot represent ${key}`);
      assert.ok(Number.isSafeInteger(field.minItems) && Number.isSafeInteger(field.maxItems));
      assert.ok(field.minItems >= 0 && field.minItems <= field.maxItems);
      assert.ok(field.uniqueItems === undefined || typeof field.uniqueItems === "boolean");
      if (field.items.type === "array") {
        const vector = field.items;
        assert.ok(Object.keys(vector).every(keyword => arrayKeywords.has(keyword)));
        assert.ok(Number.isSafeInteger(vector.maxItems) && vector.maxItems >= (vector.minItems ?? 0));
        assert.ok(Object.keys(vector.items).every(keyword => scalarKeywords.has(keyword)));
        assert.equal(vector.items.type,"integer");
        assert.ok(Number.isSafeInteger(vector.items.minimum) && Number.isSafeInteger(vector.items.maximum) &&
          vector.items.minimum <= vector.items.maximum);
      } else if (field.items.type === "object") {
        const record = field.items;
        assert.ok(Object.keys(record).every(keyword =>
          ["type","properties","required","additionalProperties","description"].includes(keyword)));
        assert.equal(record.additionalProperties,false);
        assert.deepEqual(Object.keys(record.properties).sort(),["members","sort"]);
        assert.deepEqual([...record.required].sort(),["members","sort"]);
        const {members,sort} = record.properties;
        assert.equal(sort.type,"string");
        assert.ok(Object.keys(sort).every(keyword => schemaKeywords.has(keyword)));
        assert.ok(Number.isSafeInteger(sort.maxLength) && sort.minLength === 1);
        assert.equal(members.type,"array");
        assert.ok(Object.keys(members).every(keyword => arrayKeywords.has(keyword)));
        assert.ok(Number.isSafeInteger(members.minItems) && Number.isSafeInteger(members.maxItems) &&
          members.minItems >= 2 && members.minItems <= members.maxItems && members.uniqueItems === true);
        assert.equal(members.items.type,"string");
        assert.ok(Object.keys(members.items).every(keyword => schemaKeywords.has(keyword)));
        assert.ok(Number.isSafeInteger(members.items.maxLength) && members.items.minLength === 1);
        boundedText.push([key,"items","properties","sort"],[key,"items","properties","members","items"]);
      } else {
        assert.equal(field.items.type, "string");
        assert.ok(Object.keys(field.items).every(keyword => schemaKeywords.has(keyword)));
        assert.ok(Number.isSafeInteger(field.items.maxLength) && field.items.minLength === 1);
        boundedText.push([key, "items"]);
      }
      continue;
    }
    assert.ok(Object.keys(field).every(keyword => scalarKeywords.has(keyword)),
      `${tool} registration cannot represent ${key}`);
    assert.ok(["boolean", "string", "integer"].includes(field.type));
    if (field.type === "integer") {
      assert.ok(Number.isSafeInteger(field.minimum) && Number.isSafeInteger(field.maximum) &&
        field.minimum <= field.maximum, `Invalid ${tool} integer bounds for ${key}`);
    } else {
      assert.ok(!("minimum" in field) && !("maximum" in field), `Unexpected ${tool} limits for ${key}`);
    }
    if (Object.hasOwn(field, "maxLength")) {
      assert.ok(Number.isSafeInteger(field.maxLength) && Number.isSafeInteger(field.minLength) &&
        field.minLength >= 1 && field.minLength <= field.maxLength);
      textLimits[key] = field.maxLength;
      boundedText.push([key]);
    }
  }
  return {
    inputSchema: {type, properties:fields, required, additionalProperties},
    textLimits,
    boundedText,
  };
}

function stringChoices({oneOf, description, ...rest}) {
  assert.deepEqual(rest, {});
  const alternatives = oneOf.flatMap(branch => {
    const {type, enum: allowed, const: only, description: comment, ...other} = branch;
    assert.deepEqual(other, {});
    assert.equal(type, "string");
    assert.ok((allowed === undefined) !== (only === undefined));
    return allowed ?? [only];
  });
  assert.ok(alternatives.every(value => typeof value === "string") &&
    new Set(alternatives).size === alternatives.length, "expected disjoint string choices");
  return {type:"string", enum:alternatives, ...(description === undefined ? {} : {description})};
}

async function standaloneTool(tool, root, type, schema, boundedText) {
  const structural = structuredClone(schema);
  for (const field of Object.values(structural.properties ?? {})) {
    // Nested coordinate uniqueness is checked on the copied numeric tuples
    // by the adapter. Ajv would otherwise import a deep equality runtime.
    if (field.type === "array" && field.items?.type === "array") delete field.uniqueItems;
  }
  for (const path of boundedText) {
    // The adapter makes the stricter UTF-8 byte and nonblank checks.
    const text = path.reduce((record, field) => record[field], structural.properties);
    delete text.minLength;
    delete text.maxLength;
  }
  const compiler = strictCompiler({code: {source:true, esm:true}});
  const validator = standalone(compiler, compiler.compile(structural));
  assert.ok(!/\brequire\(|^import\s/m.test(validator),
    `Unexpected ${tool} validator runtime dependency`);
  await writeFile(join(output, `validate-${tool}-tool.mjs`), validator, {flag: "wx"});
  await writeFile(join(output, `validate-${tool}-tool.d.mts`),
    `import type {${type}} from "./${root}.mjs";\n` +
    `export default function validate(value: unknown): value is ${type};\n`,
    {flag: "wx"});
}

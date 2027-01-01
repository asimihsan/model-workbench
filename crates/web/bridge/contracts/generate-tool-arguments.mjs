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

for (const [tool, type] of [
  ["verified-check", "VerifiedCheckToolArguments"],
  ["ordinary-check", "OrdinaryCheckToolArguments"],
  ["replay", "ReplayToolArguments"],
  ["replay-diagram", "ReplayDiagramToolArguments"],
  ["shorten-loop", "ShortenLoopToolArguments"],
  ["check-all", "CheckAllToolArguments"],
  ["compare-scenarios", "CompareScenariosToolArguments"],
  ["contrast", "ContrastToolArguments"],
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
      assert.ok(field.minItems > 0 && field.minItems <= field.maxItems);
      assert.ok(field.uniqueItems === undefined || typeof field.uniqueItems === "boolean");
      if (field.items.type === "array") {
        const vector = field.items;
        assert.ok(Object.keys(vector).every(keyword => arrayKeywords.has(keyword)));
        assert.ok(Number.isSafeInteger(vector.maxItems) && vector.maxItems >= (vector.minItems ?? 0));
        assert.ok(Object.keys(vector.items).every(keyword => scalarKeywords.has(keyword)));
        assert.equal(vector.items.type,"integer");
        assert.ok(Number.isSafeInteger(vector.items.minimum) && Number.isSafeInteger(vector.items.maximum) &&
          vector.items.minimum <= vector.items.maximum);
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
      assert.ok(Number.isSafeInteger(field.maxLength) && field.minLength === 1);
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
  for (const [field, child] of boundedText) {
    // The adapter makes the stricter UTF-8 byte and nonblank checks.
    const parent = structural.properties[field];
    const text = child ? parent[child] : parent;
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

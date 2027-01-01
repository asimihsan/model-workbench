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
const structural = structuredClone(definition);
delete structural.properties.source.minLength;
delete structural.properties.source.maxLength;
const compiler = strictCompiler({code: {source:true, esm:true}});
const validator = standalone(compiler, compiler.compile(structural));
assert.ok(!/\brequire\(|^import\s/m.test(validator),
  "Unexpected Describe validator runtime dependency");
await writeFile(join(output, "validate-describe-tool.mjs"), validator, {flag: "wx"});
await writeFile(join(output, "validate-describe-tool.d.mts"),
  'import type {DescribeToolArguments} from "./describe-tool-arguments.mjs";\n' +
  'export default function validate(value: unknown): value is DescribeToolArguments;\n', {flag: "wx"});

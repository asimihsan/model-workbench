import assert from "node:assert/strict";
import {readFile, writeFile} from "node:fs/promises";
import {join} from "node:path";
import standalone from "ajv/dist/standalone/index.js";
import {compile} from "json-schema-to-typescript";
import {projectSchema, strictCompiler} from "./project-schema.mjs";

const [output, ...other] = process.argv.slice(2);
assert.ok(output && !other.length, "Usage: generate-study-wire.mjs OUTPUT_DIRECTORY");
const roots = [
  {root: "study-batch-report", type: "StudyBatchReport"},
  {root: "study-batch-request", type: "StudyBatchRequest", validator: "validate-study-request"},
  {root: "wire-reply", type: "WireReply", validator: "validate-wire-reply"},
  {root: "describe-request", type: "DescribeRequest", validator: "validate-describe-request"},
  {root: "describe-reply", type: "DescribeReply", native: "WireReply", validator: "validate-describe-reply"},
];
for (const {root, type, validator, native = type} of roots) {
  const raw = JSON.parse(await readFile(join(output, `${root}.json`), "utf8"));
  if (root === "describe-request") {
    const field = "x-workbench-presentation-flags";
    const flags = raw[field];
    assert.ok(Array.isArray(flags) && flags.length > 0 &&
      new Set(flags).size === flags.length && flags.every(flag => typeof flag === "string"),
    "expected unique Describe presentation fields");
    delete raw[field];
    await writeFile(join(output, "describe-policy.mts"),
      `import type {DescribeRequest} from "./describe-request.mjs";
` +
      `export const presentationFlags = ${JSON.stringify(flags)} as const satisfies readonly (keyof DescribeRequest)[];
`,
      {flag: "wx"});
  }
  const schema = projectSchema(raw, {target: "wasm32"});
  assert.equal(schema.title, native, `unexpected ${root} declaration name`);
  schema.title = type;
  await writeFile(join(output, `${root}.d.mts`),
    await compile(schema, type, {$refOptions: {resolve: {external: false}}}), {flag: "wx"});
  if (validator) {
    const compiler = strictCompiler({code: {source: true, esm: true}});
    const source = standalone(compiler, compiler.compile(schema));
    assert.ok(!/\brequire\(|^import\s/m.test(source), `${root} validator requires a runtime dependency`);
    await writeFile(join(output, `${validator}.mjs`), source, {flag: "wx"});
    await writeFile(join(output, `${validator}.d.mts`),
      `import type {${type}} from "./${root}.mjs";\nexport default function validate(value: unknown): value is ${type};\n`,
      {flag: "wx"});
  }
}

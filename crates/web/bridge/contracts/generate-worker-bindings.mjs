import assert from "node:assert/strict";
import {readFile, writeFile} from "node:fs/promises";
import {join} from "node:path";
import standalone from "ajv/dist/standalone/index.js";
import {compile} from "json-schema-to-typescript";
import {strictCompiler} from "./project-schema.mjs";

const [output, ...other] = process.argv.slice(2);
assert.ok(output && !other.length, "Usage: generate-worker-bindings.mjs OUTPUT_DIRECTORY");
const fixtures = JSON.parse(await readFile(new URL(
  "../../../protocol/tests/fixtures/worker-envelopes.json", import.meta.url), "utf8"));
const compiler = strictCompiler({code: {source: true, esm: true}});
for (const [root, group] of [["worker-request", "requests"], ["worker-response", "responses"]]) {
  const schema = JSON.parse(await readFile(join(output, `${root}.json`), "utf8"));
  const validate = compiler.compile(schema);
  for (const entry of fixtures[group].valid) {
    assert.equal(validate(entry), true, JSON.stringify({root, entry, errors: validate.errors}));
  }
  for (const entry of fixtures[group].invalid) {
    assert.equal(validate(entry), false, JSON.stringify({root, entry}));
  }
  await writeFile(join(output, `${root}.d.mts`),
    await compile(schema, schema.title, {$refOptions: {resolve: {external: false}}}), {flag: "wx"});
  if (root === "worker-request") {
    const validator = standalone(compiler, validate);
    assert.ok(!/\brequire\(|^import\s/m.test(validator), "Worker validation requires a runtime dependency");
    await writeFile(join(output, "validate-worker-request.mjs"), validator, {flag: "wx"});
    await writeFile(join(output, "validate-worker-request.d.mts"),
      'import type {WorkerRequest} from "./worker-request.mjs";\n' +
      'export default function validate(request: unknown): request is WorkerRequest;\n', {flag: "wx"});
  }
}

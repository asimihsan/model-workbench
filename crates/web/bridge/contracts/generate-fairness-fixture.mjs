import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {mkdir, readFile, writeFile} from "node:fs/promises";
import {join} from "node:path";
import Ajv from "ajv/dist/2020.js";
import standalone from "ajv/dist/standalone/index.js";
import {compile} from "json-schema-to-typescript";

const sha256 = data => createHash("sha256").update(data).digest("hex");
const [source, output] = process.argv.slice(2);
assert.ok(source && output, "Usage: generate-fairness-fixture.mjs SCHEMA NEW_DIRECTORY");
const bytes = await readFile(source);
const root = JSON.parse(bytes);
assert.equal(root.$schema, "https://json-schema.org/draft/2020-12/schema");
assert.equal(root.title, "FairnessSelection");
const ordinal = root.properties.evidence_row;
// This pilot projects one known numeric field. Strict compilation rejects any
// additional formats until their width and schema positions are reviewed.
assert.equal(ordinal.type, "integer");
assert.equal(ordinal.format, "uint8");
assert.ok(Number.isSafeInteger(ordinal.minimum) && Number.isSafeInteger(ordinal.maximum));
const rules = structuredClone(root);
const portable = rules.properties.evidence_row;
portable.minimum = Math.max(0, ordinal.minimum);
portable.maximum = Math.min(255, ordinal.maximum);
assert.ok(portable.minimum <= portable.maximum);
delete portable.format;
const compiler = new Ajv({
  strict: true, ownProperties: true, coerceTypes: false, useDefaults: false,
  removeAdditional: false, code: {source: true, esm: true},
});
const checker = standalone(compiler, compiler.compile(rules));
assert.ok(!checker.includes("require("), "fixture validator requires a runtime dependency");
const declarations = await compile(root, "FairnessSelection", {
  $refOptions: {resolve: {external: false}},
});
const guard = [
  'import type { FairnessSelection } from "./selection.js";',
  "declare function validate(value: unknown): value is FairnessSelection;",
  "export default validate;",
  "",
].join("\n");
const files = {"validate.mjs":checker, "selection.d.ts":declarations, "validate.d.mts":guard};
await mkdir(output);
for (const [name, text] of Object.entries(files)) {
  await writeFile(join(output, name), text, {flag:"wx"});
}
const lock = await readFile(new URL("../bun.lock", import.meta.url));
await writeFile(join(output,"manifest.json"), JSON.stringify({
  fixture: "fairness_selection",
  direction: "deserialize",
  scalar_profile: "portable_uint8_decimal_u64",
  schema_sha256: sha256(bytes),
  generator_lock_sha256: sha256(lock),
  artifacts_sha256: Object.fromEntries(Object.entries(files).map(([name,text])=>[name,sha256(text)])),
}, null, 2)+"\n", {flag:"wx"});

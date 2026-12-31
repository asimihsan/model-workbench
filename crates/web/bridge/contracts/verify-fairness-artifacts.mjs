import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readdir, readFile} from "node:fs/promises";
import {join} from "node:path";

const [directory, selectionSchema, reportSchema] = process.argv.slice(2);
assert.ok(directory && selectionSchema && reportSchema,
  "Usage: verify-fairness-artifacts.mjs DIRECTORY SELECTION_SCHEMA REPORT_SCHEMA");
const artifacts = [
  "parse.d.mts", "parse.mjs", "report-validate.mjs", "selection.d.ts", "validate.d.mts", "validate.mjs",
];
const manifest = JSON.parse(await readFile(join(directory, "manifest.json"), "utf8"));
async function expectHash(path, expected) {
  const actual = createHash("sha256").update(await readFile(path)).digest("hex");
  assert.equal(actual, expected, `stale generated contract input or artifact: ${path}`);
}
assert.deepEqual((await readdir(directory)).sort(), ["manifest.json", ...artifacts].sort());
assert.deepEqual(Object.keys(manifest.artifacts_sha256).sort(), artifacts);
assert.equal(manifest.operation, "relax_fairness");
assert.equal(manifest.target, "wasm32");
assert.equal(manifest.direction, "deserialize");
await Promise.all([
  expectHash(selectionSchema, manifest.schema_sha256),
  expectHash(reportSchema, manifest.report_schema_sha256),
  expectHash(new URL("../bun.lock", import.meta.url), manifest.generator_lock_sha256),
  ...artifacts.map(file => expectHash(join(directory, file), manifest.artifacts_sha256[file])),
]);

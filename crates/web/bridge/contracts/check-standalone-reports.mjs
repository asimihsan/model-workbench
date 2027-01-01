import assert from "node:assert/strict";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";
import {checkRoots, readCases} from "./check-binding-roots.mjs";

const [directory, corpus, portableBounds] = process.argv.slice(2);
assert.ok(directory && corpus && portableBounds,
  "Usage: check-standalone-reports.mjs GENERATED CORPUS PORTABLE_BOUNDS");
const roots = Object.keys(checkRoots);
const {loadCheckValidator} = await import(pathToFileURL(resolve(directory, "load-check-validator.mjs")));
await assert.rejects(loadCheckValidator("constructor"), /unknown check binding root/);
const validators = new Map();
for (const root of roots) {
  validators.set(root, await loadCheckValidator(root));
}

const observations = new Map(roots.map(root => [root, new Set()]));
const portable = await readCases(portableBounds);
assert.equal(portable.length, 8, "missing native uint32 controls");
for (const root of ["check-v2", "check-all-v2"]) {
  const cases = portable.filter(entry => entry.root === root);
  assert.deepEqual(cases.map(entry => entry.expected), [true, true, false, false],
    `missing boundary decisions for ${root}`);
  assert.deepEqual(cases.map(({text}) => {
    const report = JSON.parse(text);
    const result = root === "check-v2" ? report.result : report.rows[0].result;
    return result.evidence.execution.direct_actions;
  }), [0, 4294967295, 4294967296, 1.5], `missing uint32 boundaries for ${root}`);
}
const candidates = await readCases(corpus);
const native = candidates.filter(entry => Object.hasOwn(entry, "producer_case"));
assert.deepEqual(native.map(({root, producer_case, expected}) => [root, producer_case, expected]).sort(), [
  ["check-all-v2", "selected-cli-cutoff", true],
  ["check-all-v2", "unfiltered-cli-batch", true],
  ["check-v2", "saved-cli-witness", true],
  ["check-v2", "saved-trace-without-witness", false],
  ["study-safety-batch-v1", "native-shared-study", true],
  ["study-safety-batch-v1", "native-study-cutoff", true],
], "missing or unexpected native producer controls");
let checked = 0;
for (const {root, text, expected} of [...candidates, ...portable]) {
  const validate = validators.get(root);
  if (!validate) continue;
  assert.equal(typeof expected, "boolean");
  assert.equal(validate(JSON.parse(text)), expected,
    `${root} case ${checked}: ${JSON.stringify(validate.errors)}`);
  observations.get(root).add(expected);
  checked++;
}
for (const [root, decisions] of observations) {
  assert.deepEqual(decisions, new Set([true, false]), `missing acceptance or rejection case for ${root}`);
}
console.log(`Standalone check/report validators agreed on ${checked} cases, including 8 native uint32 controls and ${native.length} producer cases`);

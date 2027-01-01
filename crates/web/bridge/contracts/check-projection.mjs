import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import {join} from "node:path";
import {strictCompiler} from "./project-schema.mjs";

const [mode, input, projected, decisions] = process.argv.slice(2);
const lines = file => readFileSync(file, "utf8").trimEnd().split("\n");
const cases = lines(input).map(line => JSON.parse(line));
assert.equal(cases.filter(entry => entry.generated).length, 64, "missing streaming property samples");
assert.equal(cases.filter(entry => entry.verification_accepted === true).length, 64, "missing ordered receipts");
assert.equal(cases.filter(entry => entry.verification_accepted === false).length, 64, "missing misordered receipts");
assert.deepEqual(cases.filter(entry => entry.root === "owned-enumeration-v1")
  .map(entry => JSON.parse(entry.text).limit), [0, 1, 128, 129], "missing owned enumeration boundaries");
const single = cases.find(entry => entry.root === "check-v2" && entry.expected);
assert.ok(single, "missing Rust-produced single report");
const {result, request, source_sha256} = JSON.parse(single.text);
const batchRoot = "study-safety-batch-v1";
const row = {query: {scenario: request.scenario, property: request.property, kind: "invariant"},
  check: {status: "checked", result}, trace: null};
const batch = {kind: "study_safety_batch_v1", source_sha256, work_limit_per_query: request.work_limit,
  share_safety_requested: true, shared_groups: "1", rows: [row]};
const append = (root, value, expected) => cases.push({root, text: JSON.stringify(value), expected});

if (mode === "extend") {
  append(batchRoot, batch, true);
  append(batchRoot, {...batch, rows: Array.from({length: 8}, () => row)}, true);
  append(batchRoot, {...batch, rows: []}, false);
  append(batchRoot, {...batch, rows: Array.from({length: 9}, () => row)}, false);
  append(batchRoot, {...batch, rows: [{...row, check: {status: "checked"}}]}, false);
  append(batchRoot, {...batch, rows: [{...row, trace: {status: "encoded", artifact: "raw\\ntext"}}]}, true);
  append(batchRoot, {...batch, rows: [{...row, trace: {status: "encoded"}}]}, false);
  append(batchRoot, {...batch, work_limit_per_query: "18446744073709551616"}, false);
  append(batchRoot, {...batch, kind: "study_safety_batch_v2"}, false);

  const digest = "a".repeat(64);
  const verification = {schema: "model-workbench/review-verification/v1", status: "complete",
    source_sha256: digest, inventory_sha256: digest, review_sha256: digest,
    items: [{id: 1, kind: "check", disposition: "cited"}]};
  append("review-verification-v1", verification, true);
  append("review-verification-v1", {...verification, source_sha256: digest + "\n"}, false);
  process.stdout.write(cases.map(value => JSON.stringify(value)).join("\n") + "\n");
} else {
  assert.equal(mode, "check");
  const expected = lines(decisions);
  assert.equal(expected.length, cases.length);
  const validators = new Map();
  for (const [index, {root, text, expected: accepted}] of cases.entries()) {
    if (!validators.has(root)) {
      const schema = JSON.parse(readFileSync(join(projected, `${root}.json`), "utf8"));
      validators.set(root, strictCompiler().compile(schema));
    }
    assert.equal(expected[index], String(accepted), `original ${root} case ${index}`);
    const validate = validators.get(root);
    assert.equal(validate(JSON.parse(text)), accepted, `projected ${root} case ${index}: ${JSON.stringify(validate.errors)}`);
  }
  console.log(`${cases.length} projection cases agreed with the independent original schemas`);
}

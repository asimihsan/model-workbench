'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const binding = require(path.resolve(process.argv[2]));
const fixtures = JSON.parse(fs.readFileSync(process.argv[3], 'utf8'));
const session = new binding.WorkbenchSession();
for (const [index, fixture] of fixtures.entries()) {
  const actual = JSON.parse(binding.execute(fixture.request));
  assert.deepStrictEqual(actual, fixture.expected, `WASM/native parity case ${index}`);
  const bytes = session.execute(fixture.request);
  if (actual.report?.kind === 'study_safety_batch_v1' || !actual.ok) {
    const digest = actual.ok ? require('node:crypto').createHash('sha256').update(bytes).digest('hex') : undefined;
    assert.equal(session.presentation_sha256(), digest, `batch receipt case ${index}`);
  }
  assert.deepStrictEqual(JSON.parse(bytes), actual,
    `prepared session parity case ${index}`);
  if (actual.ok && actual.report.kind === 'check') {
    for (const value of Object.values(actual.report.stats)) {
      assert.equal(typeof value, 'string');
      assert(BigInt(value) >= 0n);
    }
  }
}
session.free();
console.log(`generated JavaScript export parity: ${fixtures.length} cases passed`);

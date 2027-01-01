import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFileSync} from "node:fs";
import {createRequire} from "node:module";
import {resolve} from "node:path";
import type {WorkbenchSession} from "../crates/web/bridge/engine/engine.js";

interface NodeExports {
  execute(request: string): string;
  WorkbenchSession: new () => WorkbenchSession & {free(): void};
}

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function bindings(value: unknown): value is NodeExports {
  return record(value) && typeof value["execute"] === "function" && typeof value["WorkbenchSession"] === "function";
}

const [modulePath,fixturePath] = process.argv.slice(2);
assert(modulePath && fixturePath && process.argv.length === 4,
  "Usage: check-wasm-node.mts BINDGEN_MODULE NATIVE_FIXTURES.json");
const require = createRequire(import.meta.url);
const binding: unknown = require(resolve(modulePath));
assert(bindings(binding), "Missing generated Node engine exports");
const decoded: unknown = JSON.parse(readFileSync(fixturePath,"utf8"));
assert(Array.isArray(decoded), "Expected native parity fixture array");
const fixtures: readonly unknown[] = decoded;
const session = new binding.WorkbenchSession();
try {
  for (const [index,fixture] of fixtures.entries()) {
    assert(record(fixture) && typeof fixture["request"] === "string" && Object.hasOwn(fixture,"expected"),
      `Invalid native parity fixture ${index}`);
    const request = fixture["request"];
    const actual: unknown = JSON.parse(binding.execute(request));
    assert.deepStrictEqual(actual,fixture["expected"],`WASM/native parity case ${index}`);
    assert(record(actual) && typeof actual["ok"] === "boolean", `Expected engine envelope in case ${index}`);
    const report = actual["report"];
    if (actual["ok"]) assert(record(report), `Missing successful engine report in case ${index}`);
    const kind = record(report) ? report["kind"] : undefined;
    const bytes = session.execute(request);
    if (kind === "study_safety_batch_v1" || !actual["ok"]) {
      const digest = actual["ok"] ? createHash("sha256").update(bytes).digest("hex") : undefined;
      assert.equal(session.presentation_sha256(),digest,`batch receipt case ${index}`);
    }
    const prepared: unknown = JSON.parse(bytes);
    assert.deepStrictEqual(prepared,actual,`prepared session parity case ${index}`);
    if (actual["ok"] && record(report) && report["kind"] === "check") {
      const stats = report["stats"];
      assert(record(stats), `Expected ordinary check statistics in case ${index}`);
      for (const value of Object.values(stats)) {
        assert(typeof value === "string");
        assert(BigInt(value) >= 0n);
      }
    }
  }
} finally { session.free(); }
console.log(`generated JavaScript export parity: ${fixtures.length} cases passed`);

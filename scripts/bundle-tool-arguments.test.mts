import assert from "node:assert/strict";
import test from "node:test";

import {bundleInputSchema, bundleRequest} from "./bundle-tool.mjs";
import type {ResolveBundleToolArguments} from "./resolve-bundle-tool-arguments.mjs";

test("generated bundle admission preserves exact manifest text", () => {
  const {properties, required, additionalProperties} = bundleInputSchema;
  assert.deepEqual(required, ["entry", "bundle"]);
  assert.equal(additionalProperties, false);
  assert.equal(properties.entry.maxLength, 64);
  assert.equal(properties.bundle.maxLength, 2097152);
  for (const bundle of [' { "sources": [], "sources": [] }\n', "é".repeat(1048576)]) {
    const input: ResolveBundleToolArguments = {entry: "A-_0".repeat(16), bundle};
    assert.deepEqual(bundleRequest(input), {operation: "resolve_bundle", ...input});
  }
});

test("bundle admission rejects invalid entry IDs, byte sizes and record fields", () => {
  const base = {entry: "App", bundle: "{}"};
  for (const bad of [
    {entry: ""}, {entry: "../App"}, {entry: "App\n"}, {entry: "X".repeat(65)},
    {bundle: {}}, {bundle: " "}, {bundle: "\ud800"}, {bundle: "é".repeat(1048577)},
    {source: "X"}, {entry: undefined},
  ]) assert.equal(bundleRequest({...base, ...bad}), undefined);
  assert.equal(bundleRequest(Object.create(base)), undefined);
});

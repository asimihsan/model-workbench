import assert from "node:assert/strict";

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isDigestInventory(value: unknown): value is Record<string, string> {
  return isRecord(value) && Object.values(value).every(digest =>
    typeof digest === "string" && /^[a-f0-9]{64}$/.test(digest));
}

/** Validate the package metadata before measuring any browser work. */
export function benchmarkBuildIdentity(value: unknown, revision: string) {
  assert(isRecord(value), "Missing browser build identity");
  assert.equal(value["schema_version"], 1);
  assert.equal(value["engine"], "model-workbench-wasm");
  assert.equal(value["working_copy_dirty"], false);
  assert.equal(value["revision"], revision);
  const artifacts = value["artifacts_sha256"];
  assert(isDigestInventory(artifacts), "Invalid browser artifact hash inventory");
  return {
    ...value, schema_version:1 as const, engine:"model-workbench-wasm" as const, revision,
    working_copy_dirty:false as const, artifacts_sha256:artifacts,
  };
}

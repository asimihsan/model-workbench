import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFile} from "node:fs/promises";
import path from "node:path";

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


/** Use the exact packaged validator outside the measurement interval. */
export async function benchmarkVerifiedCheckValidator(
  distribution: string, artifacts: Readonly<Record<string, string>>,
) {
  const name = "validate-verified-check-reply.mjs";
  const bytes = await readFile(path.join(distribution,name));
  const digest = createHash("sha256").update(bytes).digest("hex");
  assert.equal(digest, artifacts[name], name);
  const module: unknown = await import(`data:text/javascript;base64,${bytes.toString("base64")}`);
  assert(isRecord(module) && typeof module["default"] === "function", "Missing verified check reply validator");
  const validate = module["default"];
  return {name, identity:{bytes:bytes.length,sha256:digest}, validate:(reply: unknown) => validate(reply) === true};
}

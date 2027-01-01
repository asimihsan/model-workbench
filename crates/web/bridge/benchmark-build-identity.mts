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

const replyValidators = {
  check:"validate-ordinary-check-reply.mjs",
  check_verified:"validate-verified-check-reply.mjs",
  continuation:"validate-continuation-reply.mjs",
  describe:"validate-describe-reply.mjs",
  replay:"validate-replay-reply.mjs",
} as const;

/** Use the exact packaged validator outside the measurement interval. */
export async function benchmarkReplyValidator(
  distribution: string, artifacts: Readonly<Record<string, string>>, operation: keyof typeof replyValidators,
) {
  return readBenchmarkReplyValidator(artifacts,operation,name => readFile(path.join(distribution,name)));
}

export async function readBenchmarkReplyValidator(
  artifacts: Readonly<Record<string, string>>,
  operation: keyof typeof replyValidators,
  readAsset: (name: string) => Promise<Buffer>,
) {
  const name = replyValidators[operation];
  const bytes = await readAsset(name);
  const digest = createHash("sha256").update(bytes).digest("hex");
  assert.equal(digest, artifacts[name], name);
  const module: unknown = await import(`data:text/javascript;base64,${bytes.toString("base64")}`);
  assert(isRecord(module) && typeof module["default"] === "function", `Missing ${operation} reply validator`);
  const validate = module["default"];
  return {name, bytes, identity:{bytes:bytes.length,sha256:digest}, validate:(reply: unknown) => validate(reply) === true};
}


const plainReportKinds = {describe:"description",check:"check",replay:"replay"} as const;

/** Require the report variant requested by a plain benchmark operation. */
export function plainBenchmarkReplyMatches(operation: unknown, reply: unknown): boolean {
  if (!isRecord(reply) || reply["ok"] !== true || !isRecord(reply["report"])) return false;
  const report = reply["report"];
  switch (operation) {
    case "describe":
    case "check":
      return report["kind"] === plainReportKinds[operation];
    case "choices":
      return report["kind"] === "continuation_choices";
    case "branch":
      return report["kind"] === "continuation_check";
    case "replay":
      return report["kind"] === plainReportKinds.replay &&
        !Object.hasOwn(report,"fairness") && !Object.hasOwn(report,"guards");
    default:
      return false;
  }
}

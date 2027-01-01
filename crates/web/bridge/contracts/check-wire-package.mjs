import assert from "node:assert/strict";
import {readFile, readdir} from "node:fs/promises";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";

import {engineAssets, readPackageStamp, readStampedAsset} from "./check-package-assets.mjs";

const [revision, compiled, defaultDist, fallbackDist, generated, ...extra] = process.argv.slice(2);
assert.ok(revision && /^[a-f0-9]{40}$/.test(revision) && compiled && defaultDist && fallbackDist && generated &&
  extra.length === 0, "Usage: check-wire-package.mjs REVISION COMPILED DEFAULT_DIST FALLBACK_DIST GENERATED_TRANSPORTS");

const expected = JSON.parse(await readFile(compiled, "utf8"));
const inventoryName = "wire-operation-roots.json";
const isTransport = name => /^(?:[a-z][a-z0-9-]*-transport\.js|validate-[a-z][a-z0-9-]*-reply\.mjs)$/.test(name);
const generatedNames = (await readdir(generated)).filter(isTransport).sort();
assert.ok(generatedNames.length > 0, "missing generated transport artifacts");
const generatedBytes = new Map(await Promise.all(generatedNames.map(async name =>
  [name, await readFile(resolve(generated, name))])));
assert.deepEqual(JSON.parse(await readFile(resolve(generated, inventoryName), "utf8")), expected,
  "generated wire roots differ from compiled operations");
const source = await readFile(new URL("../../../../examples/structural-proof/publishing.model", import.meta.url), "utf8");
const probe = JSON.stringify({operation: "check_verified", source, scenario: "S", property: "Valid",
  solver: "auto", options: {work_limit: "0"}});
for (const [profile, distribution, solver] of [
  ["default", defaultDist, "owned"],
  ["fallback", fallbackDist, "exhaustive"],
]) {
  const stamp = await readPackageStamp(distribution, revision);
  const [loader, wasm] = engineAssets;
  await readStampedAsset(distribution, stamp, loader);
  const module = await readStampedAsset(distribution, stamp, wasm);
  const packaged = await readStampedAsset(distribution, stamp, inventoryName);
  assert.deepEqual(JSON.parse(packaged), expected, `${profile} packaged wire roots differ from compiled operations`);
  assert.deepEqual((await readdir(distribution)).filter(isTransport).sort(), generatedNames,
    `${profile} missing or orphaned transport artifact`);
  assert.deepEqual(Object.keys(stamp.artifacts_sha256).filter(isTransport).sort(), generatedNames,
    `${profile} unstamped or orphaned transport artifact`);
  for (const [name, expectedBytes] of generatedBytes) {
    const bytes = await readStampedAsset(distribution, stamp, name);
    assert.ok(bytes.equals(expectedBytes), `${profile} stale generated transport artifact ${name}`);
  }
  const engine = await import(pathToFileURL(resolve(distribution, loader)));
  await engine.default({module_or_path: module});
  assert.deepEqual(JSON.parse(engine.wire_operations()), expected, `${profile} WASM exports different wire operations`);
  const selection = JSON.parse(engine.execute(probe));
  assert.equal(selection.ok, true, `${profile} solver probe failed`);
  assert.equal(selection.report.result.verdict, "cutoff", `${profile} solver probe performed work`);
  assert.equal(selection.report.result.solver.selected, solver, `unexpected solver for ${profile} package`);
  console.log(JSON.stringify({revision, profile, solver, operations: expected.length,
    inventory_sha256: stamp.artifacts_sha256["wire-operation-roots.json"]}));
}

import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFile, readdir} from "node:fs/promises";
import {join} from "node:path";

export const bindingDirectory = "check-bindings";
export const engineAssets = ["pkg/engine.js", "pkg/engine_bg.wasm"];
export const sha256 = value => createHash("sha256").update(value).digest("hex");

export async function readPackageStamp(distribution, revision) {
  const stamp = JSON.parse(await readFile(join(distribution, "build.json"), "utf8"));
  assert.equal(stamp.revision, revision, `wrong build revision in ${distribution}`);
  assert.equal(stamp.working_copy_dirty, false, `dirty build in ${distribution}`);
  return stamp;
}

export async function readStampedAsset(distribution, stamp, name) {
  const expected = stamp.artifacts_sha256[name];
  assert.match(expected ?? "", /^[a-f0-9]{64}$/, `missing build artifact digest ${distribution}/${name}`);
  const bytes = await readFile(join(distribution, name));
  assert.equal(sha256(bytes), expected, `stale build artifact ${distribution}/${name}`);
  return bytes;
}

export async function readBindingPackage(distribution, revision, expectedFiles) {
  const stamp = await readPackageStamp(distribution, revision);

  const names = [...expectedFiles.keys()].sort();
  const paths = names.map(name => `${bindingDirectory}/${name}`);
  assert.deepEqual((await readdir(join(distribution, bindingDirectory))).sort(), names,
    `missing or orphaned binding file in ${distribution}`);
  assert.deepEqual(Object.keys(stamp.artifacts_sha256)
    .filter(name => name.startsWith(`${bindingDirectory}/`)).sort(), paths,
    `untracked binding artifact in ${distribution}`);

  const files = new Map();
  for (const name of [...engineAssets, ...paths]) {
    const bytes = await readStampedAsset(distribution, stamp, name);
    if (name.startsWith(`${bindingDirectory}/`)) {
      const expected = expectedFiles.get(name.slice(bindingDirectory.length + 1));
      assert.ok(bytes.equals(expected), `stale generated binding ${distribution}/${name}`);
    }
    files.set(name, bytes);
  }
  return files;
}

import assert from "node:assert/strict";
import {mkdir, mkdtemp, rm, writeFile} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join} from "node:path";
import test from "node:test";
import {bindingDirectory, engineAssets, readBindingPackage, sha256} from "./check-package-assets.mjs";

test("both the build manifest and current generation constrain binding bytes", async t => {
  const revision = "a".repeat(40);
  const dist = await mkdtemp(join(tmpdir(), "binding-package-"));
  t.after(() => rm(dist, {recursive: true}));
  await mkdir(join(dist, bindingDirectory));
  await mkdir(join(dist, "pkg"));

  const name = "load-check-validator.mjs";
  const binding = `${bindingDirectory}/${name}`;
  const original = Buffer.from("export {};");
  const expected = new Map([[name, original]]);
  const stamp = {revision, working_copy_dirty: false, artifacts_sha256: {[binding]: sha256(original)}};
  for (const file of engineAssets) {
    await writeFile(join(dist, file), file);
    stamp.artifacts_sha256[file] = sha256(file);
  }
  const writeManifest = () => writeFile(join(dist, "build.json"), JSON.stringify(stamp));
  await writeFile(join(dist, binding), original);
  await writeManifest();
  assert.deepEqual((await readBindingPackage(dist, revision, expected)).get(binding), original);

  delete stamp.artifacts_sha256[engineAssets[0]];
  await writeManifest();
  await assert.rejects(readBindingPackage(dist, revision, expected), /missing build artifact digest/);
  stamp.artifacts_sha256[engineAssets[0]] = sha256(engineAssets[0]);
  await writeManifest();

  const altered = Buffer.from("export const stale = true;");
  await writeFile(join(dist, binding), altered);
  await assert.rejects(readBindingPackage(dist, revision, expected), /stale build artifact/);
  stamp.artifacts_sha256[binding] = sha256(altered);
  await writeManifest();
  await assert.rejects(readBindingPackage(dist, revision, expected), /stale generated binding/);
  await writeFile(join(dist, bindingDirectory, "orphan.mjs"), "");
  await assert.rejects(readBindingPackage(dist, revision, expected), /missing or orphaned binding file/);
});

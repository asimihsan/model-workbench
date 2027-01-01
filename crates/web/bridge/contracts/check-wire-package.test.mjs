import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdir, mkdtemp, rm, writeFile} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join} from "node:path";
import test from "node:test";
import {fileURLToPath} from "node:url";

import {sha256} from "./check-package-assets.mjs";

const revision = "a".repeat(40);
const checker = fileURLToPath(new URL("./check-wire-package.mjs", import.meta.url));
const expected = [
  {
    variant: "Describe",
    name: "describe",
    request_root: "wire-describe-request",
    reply_root: "wire-describe-reply",
  },
  {
    variant: "Check",
    name: "check",
    request_root: "wire-check-request",
    reply_root: "wire-ordinary-check-reply",
  },
];

async function writePackage(directory, solver, roots, exports = expected) {
  await mkdir(join(directory, "pkg"), {recursive: true});
  // Stub the engine API. The release task also checks both real WASM packages.
  const reply = {ok: true, report: {result: {verdict: "cutoff", solver: {selected: solver}}}};
  const loader = `
export default async function initialize() {}
export const wire_operations = () => JSON.stringify(${JSON.stringify(exports)});
export const execute = () => JSON.stringify(${JSON.stringify(reply)});
`;
  const assets = {
    "pkg/engine.js": loader,
    "pkg/engine_bg.wasm": Buffer.from([0]),
    "wire-operation-roots.json": JSON.stringify(roots),
  };
  const digests = {};
  for (const [name, bytes] of Object.entries(assets)) {
    await writeFile(join(directory, name), bytes);
    digests[name] = sha256(bytes);
  }
  await writeFile(join(directory, "build.json"), JSON.stringify({
    revision,
    working_copy_dirty: false,
    artifacts_sha256: digests,
  }));
}

test("the package stamp, compiled inventory and engine exports must agree", async t => {
  const root = await mkdtemp(join(tmpdir(), "wire-package-"));
  t.after(() => rm(root, {recursive: true}));
  const compiled = join(root, "compiled.json");
  const owned = join(root, "default");
  const fallback = join(root, "fallback");
  await writeFile(compiled, JSON.stringify(expected));
  await writePackage(owned, "owned", expected);
  await writePackage(fallback, "exhaustive", expected);

  const verify = () => spawnSync(
    process.execPath, [checker, revision, compiled, owned, fallback], {encoding: "utf8"},
  );
  const valid = verify();
  assert.equal(valid.status, 0, valid.stderr);
  const checked = valid.stdout.trim().split("\n").map(line => JSON.parse(line));
  assert.deepEqual(checked.map(({profile, operations}) => [profile, operations]), [
    ["default", expected.length],
    ["fallback", expected.length],
  ]);

  const changes = [
    ["missing", expected.slice(1)],
    ["extra", [...expected, {...expected[0], name: "unexpected_operation"}]],
    ["stale request root", [{...expected[0], request_root: "wire-stale-request"}, expected[1]]],
    ["stale reply root", [{...expected[0], reply_root: "wire-stale-reply"}, expected[1]]],
  ];
  for (const [name, inventory] of changes) {
    await t.test(name, async () => {
      await writePackage(owned, "owned", inventory);
      const result = verify();
      assert.equal(result.status, 1, result.stderr);
      assert.match(result.stderr, /default packaged wire roots differ from compiled operations/);
    });
  }

  await t.test("the fallback engine exports a different inventory", async () => {
    await writePackage(owned, "owned", expected);
    await writePackage(fallback, "exhaustive", expected, expected.slice(1));
    const result = verify();
    assert.equal(result.status, 1, result.stderr);
    assert.match(result.stderr, /fallback WASM exports different wire operations/);
  });
});

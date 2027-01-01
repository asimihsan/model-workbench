import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdir, mkdtemp, readFile, rm, writeFile} from "node:fs/promises";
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

const transports = {
  "check-transport.js": "export const check = () => {};",
  "validate-ordinary-check-reply.mjs": "export default () => true;",
};

async function writePackage(directory, solver, roots, exports = expected, staged = transports) {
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
    ...staged,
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
  const generated = join(root, "generated");
  const owned = join(root, "default");
  const fallback = join(root, "fallback");
  await writeFile(compiled, JSON.stringify(expected));
  await mkdir(generated);
  for (const [name, bytes] of Object.entries({...transports, "wire-operation-roots.json": JSON.stringify(expected)})) {
    await writeFile(join(generated, name), bytes);
  }
  await writePackage(owned, "owned", expected);
  await writePackage(fallback, "exhaustive", expected);

  const verify = () => spawnSync(
    process.execPath, [checker, revision, compiled, owned, fallback, generated], {encoding: "utf8"},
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

  await writePackage(owned, "owned", expected);
  await t.test("a generated adapter must be present in the package", async () => {
    const file = join(owned, "check-transport.js");
    await rm(file);
    const result = verify();
    assert.equal(result.status, 1, result.stderr);
    assert.match(result.stderr, /default missing or orphaned transport artifact/);
    await writeFile(file, transports["check-transport.js"]);
  });

  await t.test("an extra reply validator is rejected even when stamped", async () => {
    const name = "validate-obsolete-reply.mjs";
    await writePackage(owned, "owned", expected, expected, {...transports, [name]: "export default () => true;"});
    const result = verify();
    assert.equal(result.status, 1, result.stderr);
    assert.match(result.stderr, /default missing or orphaned transport artifact/);
    await rm(join(owned, name));
    await writePackage(owned, "owned", expected);
  });

  await t.test("an existing validator must appear in the package stamp", async () => {
    const path = join(owned, "build.json");
    const stamp = JSON.parse(await readFile(path, "utf8"));
    delete stamp.artifacts_sha256["validate-ordinary-check-reply.mjs"];
    await writeFile(path, JSON.stringify(stamp));
    const result = verify();
    assert.equal(result.status, 1, result.stderr);
    assert.match(result.stderr, /default unstamped or orphaned transport artifact/);
    await writePackage(owned, "owned", expected);
  });

  await t.test("a correctly stamped validator must still match regeneration", async () => {
    const filename = "validate-ordinary-check-reply.mjs";
    await writePackage(fallback, "exhaustive", expected, expected, {...transports, [filename]: "export default () => false;"});
    const result = verify();
    assert.equal(result.status, 1, result.stderr);
    assert.match(result.stderr, /fallback stale generated transport artifact validate-ordinary-check-reply.mjs/);
  });

  await t.test("the fallback engine exports a different inventory", async () => {
    await writePackage(owned, "owned", expected);
    await writePackage(fallback, "exhaustive", expected, expected.slice(1));
    const result = verify();
    assert.equal(result.status, 1, result.stderr);
    assert.match(result.stderr, /fallback WASM exports different wire operations/);
  });
});

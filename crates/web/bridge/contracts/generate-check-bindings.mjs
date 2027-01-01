import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {mkdir, readFile, readdir, rm, writeFile} from "node:fs/promises";
import {join} from "node:path";
import standalone from "ajv/dist/standalone/index.js";
import {compile} from "json-schema-to-typescript";
import {checkRoots} from "./check-binding-roots.mjs";
import {strictCompiler} from "./project-schema.mjs";

const hash = bytes => createHash("sha256").update(bytes).digest("hex");

async function inputs(projected) {
  const schemas = new Map();
  for (const root of Object.keys(checkRoots)) {
    schemas.set(root, await readFile(join(projected, `${root}.json`)));
  }
  const lock = await readFile(new URL("../bun.lock", import.meta.url));
  const generator = await readFile(new URL(import.meta.url));
  const compilerPolicy = await readFile(new URL("./project-schema.mjs", import.meta.url));
  return {schemas, manifest: {
    target: "wasm32",
    direction: "serialize",
    generator_sha256: hash(generator),
    compiler_policy_sha256: hash(compilerPolicy),
    roots_sha256: hash(JSON.stringify(checkRoots)),
    generator_lock_sha256: hash(lock),
    schemas_sha256: Object.fromEntries(Array.from(schemas, ([root, bytes]) => [root, hash(bytes)])),
  }};
}

function artifactNames() {
  return Object.keys(checkRoots).flatMap(root => [`${root}.mjs`, `${root}.d.ts`]);
}

async function generate(projected, output) {
  const {schemas, manifest} = await inputs(projected);
  const files = new Map();
  for (const [root, bytes] of schemas) {
    const schema = JSON.parse(bytes);
    const title = checkRoots[root];
    assert.equal(schema.title, title, `unexpected ${root} root type`);
    const compiler = strictCompiler({code: {source: true, esm: true}});
    const validator = standalone(compiler, compiler.compile(schema));
    assert.ok(!/\brequire\(|^import\s/m.test(validator), `${root} validator requires a runtime dependency`);
    files.set(`${root}.mjs`, validator);
    files.set(`${root}.d.ts`, await compile(schema, title, {$refOptions: {resolve: {external: false}}}));
  }

  await mkdir(output);
  try {
    for (const [name, contents] of files) {
      await writeFile(join(output, name), contents, {flag: "wx"});
    }
    const artifacts_sha256 = Object.fromEntries(Array.from(files, ([name, value]) => [name, hash(value)]));
    await writeFile(join(output, "manifest.json"), JSON.stringify({...manifest, artifacts_sha256}, null, 2) + "\n",
      {flag: "wx"});
  } catch (error) {
    await rm(output, {recursive: true, force: true});
    throw error;
  }
}

async function verify(projected, output) {
  const {manifest} = await inputs(projected);
  const artifacts = artifactNames();
  assert.deepEqual((await readdir(output)).sort(), ["manifest.json", ...artifacts].sort(),
    "missing or orphaned check binding artifact");
  const artifacts_sha256 = Object.fromEntries(await Promise.all(artifacts.map(async name =>
    [name, hash(await readFile(join(output, name)))])));
  assert.deepEqual(JSON.parse(await readFile(join(output, "manifest.json"), "utf8")),
    {...manifest, artifacts_sha256}, "stale check binding input or artifact");
}

const [mode, projected, output, ...extra] = process.argv.slice(2);
assert.ok(projected && output && extra.length === 0, "Usage: generate-check-bindings.mjs generate|verify PROJECTED OUTPUT");
if (mode === "generate") await generate(projected, output);
else if (mode === "verify") await verify(projected, output);
else throw new Error(`Unknown mode: ${mode}`);

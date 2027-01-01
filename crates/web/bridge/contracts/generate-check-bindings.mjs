import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {mkdir, readFile, readdir, rm, writeFile} from "node:fs/promises";
import {join} from "node:path";
import standalone from "ajv/dist/standalone/index.js";
import {compile} from "json-schema-to-typescript";
import {checkRoots} from "./check-binding-roots.mjs";
import {projectSchema, strictCompiler} from "./project-schema.mjs";

const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const studyRoot = "study-safety-batch-v1";

async function inputs(retained, study) {
  const schemas = new Map();
  for (const root of Object.keys(checkRoots)) {
    const source = root === studyRoot ? study : join(retained, `${root}.json`);
    schemas.set(root, await readFile(source));
  }
  const lock = await readFile(new URL("../bun.lock", import.meta.url));
  const generator = await readFile(new URL(import.meta.url));
  const compilerPolicy = await readFile(new URL("./project-schema.mjs", import.meta.url));
  const rewritePolicy = await readFile(new URL("./conditional-projections.json", import.meta.url));
  return {schemas, rewrites: JSON.parse(rewritePolicy), manifest: {
    target: "wasm32",
    direction: "serialize",
    generator_sha256: hash(generator),
    compiler_policy_sha256: hash(compilerPolicy),
    rewrite_policy_sha256: hash(rewritePolicy),
    roots_sha256: hash(JSON.stringify(checkRoots)),
    generator_lock_sha256: hash(lock),
    schemas_sha256: Object.fromEntries(Array.from(schemas, ([root, bytes]) => [root, hash(bytes)])),
  }};
}

function artifactNames() {
  return ["load-check-validator.mjs", "load-check-validator.d.mts",
    ...Object.keys(checkRoots).flatMap(root => [`${root}.mjs`, `${root}.d.ts`])];
}

function lazyLoader() {
  const routes = Object.entries(checkRoots);
  const module = [
    "const loads = Object.freeze({",
    ...routes.map(([root]) => `  "${root}": () => import("./${root}.mjs"),`),
    "});",
    "export async function loadCheckValidator(root) {",
    '  if (typeof root !== "string" || !Object.hasOwn(loads, root)) {',
    '    throw new RangeError("unknown check binding root");',
    "  }",
    "  return (await loads[root]()).default;",
    "}",
    "",
  ].join("\n");
  const declaration = [
    ...routes.map(([root, title]) => `import type {${title}} from "./${root}.js";`),
    "interface CheckReports {",
    ...routes.map(([root, title]) => `  "${root}": ${title};`),
    "}",
    "export type CheckBindingRoot = keyof CheckReports;",
    "export function loadCheckValidator<Root extends CheckBindingRoot>(root: Root):",
    "  Promise<(value: unknown) => value is CheckReports[Root]>;",
    "",
  ].join("\n");
  return [["load-check-validator.mjs", module], ["load-check-validator.d.mts", declaration]];
}

async function generate(retained, study, output) {
  const {schemas, rewrites, manifest} = await inputs(retained, study);
  const files = new Map(lazyLoader());
  for (const [root, bytes] of schemas) {
    const schema = projectSchema(JSON.parse(bytes), {target: manifest.target, rewrites: rewrites[root]});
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

async function verify(retained, study, output) {
  const {manifest} = await inputs(retained, study);
  const artifacts = artifactNames();
  assert.deepEqual((await readdir(output)).sort(), ["manifest.json", ...artifacts].sort(),
    "missing or orphaned check binding artifact");
  const artifacts_sha256 = Object.fromEntries(await Promise.all(artifacts.map(async name =>
    [name, hash(await readFile(join(output, name)))])));
  assert.deepEqual(JSON.parse(await readFile(join(output, "manifest.json"), "utf8")),
    {...manifest, artifacts_sha256}, "stale check binding input or artifact");
}

const [mode, retained, study, output, ...extra] = process.argv.slice(2);
assert.ok(retained && study && output && extra.length === 0,
  "Usage: generate-check-bindings.mjs generate|verify RETAINED_SCHEMAS STUDY_SCHEMA OUTPUT");
if (mode === "generate") await generate(retained, study, output);
else if (mode === "verify") await verify(retained, study, output);
else throw new Error(`Unknown mode: ${mode}`);

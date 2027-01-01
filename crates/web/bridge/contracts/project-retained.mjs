import assert from "node:assert/strict";
import {mkdir, readFile, writeFile} from "node:fs/promises";
import {join} from "node:path";
import {compile} from "json-schema-to-typescript";
import {projectSchema, strictCompiler} from "./project-schema.mjs";

const [roots, manifest, studyBatch, output] = process.argv.slice(2);
assert.ok(roots && manifest && studyBatch && output,
  "Usage: project-retained.mjs SCHEMAS MANIFEST STUDY_BATCH OUTPUT");
const entries = JSON.parse(await readFile(manifest, "utf8"));
const approved = JSON.parse(await readFile(new URL("./conditional-projections.json", import.meta.url)));
const retained = entries.filter(entry => entry.retained).map(entry => entry.name);
for (const name of Object.keys(approved)) assert.ok(retained.includes(name), `Unknown rewrite root ${name}`);

const project = (schema, name) => {
  try {
    const projected = projectSchema(schema, {target: "wasm32", rewrites: approved[name]});
    strictCompiler().compile(projected);
    return projected;
  } catch (error) {
    throw new Error(`${name}: ${error.message}`, {cause: error});
  }
};

const files = new Map();
for (const name of retained) {
  files.set(`${name}.json`, project(JSON.parse(await readFile(join(roots, `${name}.json`), "utf8")), name));
}
const study = project(JSON.parse(await readFile(studyBatch, "utf8")), "study-safety-batch-v1");
files.set("study-safety-batch-v1.json", study);
const declarationRoots = [
  ["study-safety-batch-v1", study, "StudyBatchReport"],
  ["owned-enumeration-v1", files.get("owned-enumeration-v1.json"), "Report"],
];
const declarations = new Map();
for (const [root, schema, name] of declarationRoots) {
  declarations.set(`${root}.d.ts`, await compile(schema, name, {$refOptions: {resolve: {external: false}}}));
}
await mkdir(output);
for (const [name, schema] of files) {
  await writeFile(join(output, name), JSON.stringify(schema, null, 2) + "\n", {flag: "wx"});
}
for (const [name, declaration] of declarations) {
  await writeFile(join(output, name), declaration, {flag: "wx"});
}
console.log(`Strict Ajv compiled ${retained.length} retained roots and the concrete study batch`);

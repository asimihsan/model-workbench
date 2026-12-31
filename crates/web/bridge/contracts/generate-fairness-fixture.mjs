import assert from "node:assert/strict";
import {execFileSync} from "node:child_process";
import {createHash} from "node:crypto";
import {mkdir, readFile, rm, writeFile} from "node:fs/promises";
import {join, resolve} from "node:path";
import {fileURLToPath} from "node:url";
import standalone from "ajv/dist/standalone/index.js";
import {compile} from "json-schema-to-typescript";
import {projectSchema, strictCompiler} from "./project-schema.mjs";

const sha256 = data => createHash("sha256").update(data).digest("hex");
const [source, reportSource, output] = process.argv.slice(2);
assert.ok(source && reportSource && output, "Usage: generate-fairness-fixture.mjs SCHEMA REPORT_SCHEMA NEW_DIRECTORY");
const bytes = await readFile(source);
const root = JSON.parse(bytes);
assert.equal(root.title, "FairnessSelection");
const target = "wasm32";
const rules = projectSchema(root, {target});
const compiler = strictCompiler({code: {source: true, esm: true}});
const checker = standalone(compiler, compiler.compile(rules));
const reportBytes = await readFile(reportSource);
const reportRules = projectSchema(JSON.parse(reportBytes), {target});
const reportChecker = standalone(compiler, compiler.compile(reportRules));
assert.ok(!checker.includes("require(") && !reportChecker.includes("require("),
  "fixture validators require a runtime dependency");
const declarations = await compile(rules, "FairnessSelection", {
  $refOptions: {resolve: {external: false}},
});
const guard = [
  "declare const validate: {",
  "  (value: unknown): boolean;",
  "  readonly errors?: readonly { keyword: string; instancePath: string; params: Readonly<Record<string, unknown>> }[] | null;",
  "};",
  "export default validate;",
  "",
].join("\n");
const parser = await readFile(new URL("./parse-fairness-selection.mjs", import.meta.url), "utf8");
const files = {
  "validate.mjs": checker, "report-validate.mjs": reportChecker,
  "selection.d.ts": declarations, "validate.d.mts": guard, "parse.mjs": parser,
};
await mkdir(output);
try {
  for (const [name, text] of Object.entries(files)) {
    await writeFile(join(output, name), text, {flag:"wx"});
  }
  const tsc = fileURLToPath(new URL("../node_modules/typescript/bin/tsc", import.meta.url));
  execFileSync(process.execPath, [tsc, "--strict", "--exactOptionalPropertyTypes",
    "--noUncheckedIndexedAccess", "--noPropertyAccessFromIndexSignature", "--target", "ES2023",
    "--module", "NodeNext", "--allowJs", "--checkJs", "--declaration", "--emitDeclarationOnly",
    "--noEmitOnError", resolve(output, "parse.mjs")], {stdio:"inherit"});
  files["parse.d.mts"] = await readFile(join(output, "parse.d.mts"), "utf8");
  const lock = await readFile(new URL("../bun.lock", import.meta.url));
  await writeFile(join(output,"manifest.json"), JSON.stringify({
    fixture: "fairness_selection",
    direction: "deserialize",
    target,
    operation: "relax_fairness",
    scalar_profile: "portable_uint8_decimal_u64",
    schema_sha256: sha256(bytes),
    report_schema_sha256: sha256(reportBytes),
    generator_lock_sha256: sha256(lock),
    artifacts_sha256: Object.fromEntries(Object.entries(files).map(([name,text])=>[name,sha256(text)])),
  }, null, 2)+"\n", {flag:"wx"});
} catch (error) {
  await rm(output,{recursive:true,force:true});
  throw error;
}

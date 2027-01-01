// Track every entry point, including feature-gated variants. An entry names
// a WebMCP tool or records the missing workflow for the next product change.
import assert from "node:assert/strict";
import {execFile} from "node:child_process";
import test from "node:test";
import {mkdtemp, readFile, rm} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join} from "node:path";
import {fileURLToPath} from "node:url";
import {promisify} from "node:util";

import {stagedModule} from "./staged-web-runtime.mjs";
import {inventory, mappedNames, verifyMappings} from "./webmcp-inventory.mjs";
const {install} = await stagedModule("webmcp.js");
const root = fileURLToPath(new URL("../", import.meta.url));
const execute = promisify(execFile);

async function readOperations() {
  const staged = process.env.WORKBENCH_RUNTIME_DIR;
  if (staged) return readFile(join(staged, "wire-operations.json"), "utf8");
  const {stdout} = await execute("bash", [join(root, "mise-tasks/contracts/wire-inventory")], {
    cwd: root, env: {...process.env, MISE_PROJECT_ROOT: root},
  });
  return stdout;
}

async function readPortableOperations() {
  const staged = process.env.WORKBENCH_RUNTIME_DIR;
  if (staged) return readFile(join(staged, "wire-operation-roots.json"), "utf8");
  const temporary = await mkdtemp(join(tmpdir(), "workbench-portable-operations-"));
  try {
    const output = join(temporary, "wire-operation-roots.json");
    await execute("cargo", [
      "run", "--quiet", "--locked", "-p", "model-workbench-protocol",
      "--features", "report-schema", "--example", "schema_export", "--", "wire-operations", output,
    ], {cwd: root});
    return await readFile(output, "utf8");
  } finally {
    await rm(temporary, {recursive: true, force: true});
  }
}

const operations = JSON.parse(await readOperations());
const portable = JSON.parse(await readPortableOperations());
const routes = operations.map(item => item.variant);

test("the compiled browser profile exports exactly its declared wire operations", () => {
  assert.deepEqual(operations, portable, "compiled browser operations differ from the packaged schemas");
  assert.equal(operations.length, 22);
  assert.equal(new Set(routes).size, routes.length);
  assert.equal(new Set(operations.map(item => item.name)).size, routes.length);
  for (const {name, variant} of operations) {
    const expected = variant.replace(/([a-z0-9])([A-Z])/g, "$1_$2").toLowerCase();
    assert.equal(name, expected, variant);
  }
});

test("each browser dispatch variant has a tool or an explicit gap", async () => {
  const registered = [];
  globalThis.window = new EventTarget();
  await install({registerTool: tool => registered.push(tool.name)});
  assert.ok(registered.every(name => name.startsWith("model_workbench_")));
  const tools = registered.map(name => name.slice("model_workbench_".length)).sort();
  verifyMappings({wire: routes, tool: tools});
  const guide = await readFile(new URL("../crates/web/guide.md",import.meta.url),"utf8");
  assert.deepEqual(mappedNames("tool"), Array.from(guide.matchAll(/^- `model_workbench_(\w+)`/gm), m=>m[1]).sort());
});

test("missing browser routes and unclassified tool gaps fail independently", async () => {
  assert.throws(() => verifyMappings({wire: routes.filter(name => name !== "Describe")}), /wire mappings/);
  const omitted = inventory.filter(row => row[1] !== "Describe");
  assert.throws(() => verifyMappings({wire: routes}, omitted), /wire mappings/);
  const unclassified = inventory.map(row => row[0] === "ReducedBatch" ? ["ReducedBatch", "", "", ""] : row);
  assert.throws(() => verifyMappings({wire: routes}, unclassified), /unclassified tool gap.*ReducedBatch/);
});

test("registered decimal budgets match request admission at the work cap", async () => {
  globalThis.window = new EventTarget();
  const tools = new Map();
  await install({registerTool: tool => tools.set(tool.name, tool)});
  const query = {source:"model Test {}",scenario:"A",property:"B"};
  const signal = AbortSignal.abort();
  const previousWorker = globalThis.Worker;
  let workers = 0;
  globalThis.Worker = class { constructor() { workers++; } };
  try {
    for (const [name, key, args] of [
      ["check","work_limit",query],
      ["replay","guard_work_limit",{source:query.source,trace:"{}",work_limit:"1",explain_fairness:true}],
      ["inspect_reduction","analysis_work_limit",{...query,work_limit:"1"}],
    ]) {
      const tool = tools.get("model_workbench_"+name);
      const pattern = new RegExp(tool.inputSchema.properties[key].pattern);
      for (const value of ["0","1","999999","1000000","4999999","5000000","5000001",
          "9999999","50000000","00","5\n","5\r","5\u2028","+1","-1",1]) {
        const accepted = typeof value === "string" && /^(?:0|[1-9][0-9]*)(?![\s\S])/.test(value)
          && Number(value) <= 5000000;
        const label = `${name} ${key} ${JSON.stringify(value)}`;
        assert.equal(typeof value === "string" && pattern.test(value), accepted, label);
        const result = await tool.execute({...args,[key]:value},{signal});
        assert.equal(result.status, accepted ? "cancelled" : "invalid_input", label);
      }
    }
    assert.equal(workers,0);
  } finally {
    globalThis.Worker = previousWorker;
  }
});

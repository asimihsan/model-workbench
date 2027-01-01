// Track every entry point, including feature-gated variants. An entry names
// a WebMCP tool or records the missing workflow for the next product change.
import assert from "node:assert/strict";
import {execFile} from "node:child_process";
import test, {type TestContext} from "node:test";
import {mkdtemp, readFile, rm} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join} from "node:path";
import {fileURLToPath} from "node:url";
import {promisify} from "node:util";

import type {ModelContext} from "../crates/web/bridge/runtime/model-context.js";
import {stagedModule} from "./staged-web-runtime.mjs";
import {inventory, mappedNames, verifyMappings} from "./webmcp-inventory.mts";
const {install} = await stagedModule("webmcp.js");
const root = fileURLToPath(new URL("../", import.meta.url));
const execute = promisify(execFile);

async function readOperations() {
  const staged = process.env["WORKBENCH_RUNTIME_DIR"];
  if (staged) return readFile(join(staged, "wire-operations.json"), "utf8");
  const {stdout} = await execute("bash", [join(root, "mise-tasks/contracts/wire-inventory")], {
    cwd: root, env: {...process.env, MISE_PROJECT_ROOT: root},
  });
  return stdout;
}

async function readPortableOperations() {
  const staged = process.env["WORKBENCH_RUNTIME_DIR"];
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

function parseOperations(raw: string) {
  const data: unknown = JSON.parse(raw);
  assert(Array.isArray(data), "wire operation inventory must be an array");
  return data.map((entry: unknown) => {
    assert(entry && typeof entry === "object" && !Array.isArray(entry),
      "wire operation must be an object");
    assert.deepEqual(Object.keys(entry).sort(), ["name", "reply_root", "request_root", "variant"],
      "unexpected wire operation fields");
    assert("name" in entry && typeof entry.name === "string");
    assert("reply_root" in entry && typeof entry.reply_root === "string");
    assert("request_root" in entry && typeof entry.request_root === "string");
    assert("variant" in entry && typeof entry.variant === "string");
    return {name: entry.name, reply_root: entry.reply_root, request_root: entry.request_root, variant: entry.variant};
  });
}

const operations = parseOperations(await readOperations());
const portable = parseOperations(await readPortableOperations());
const routes = operations.map(item => item.variant);

function installWindow(t: TestContext) {
  const previous = Object.getOwnPropertyDescriptor(globalThis, "window");
  Object.defineProperty(globalThis, "window", {value: new EventTarget(), configurable: true});
  t.after(() => {
    if (previous) Object.defineProperty(globalThis, "window", previous);
    else Reflect.deleteProperty(globalThis, "window");
  });
}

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

test("each browser dispatch variant has a tool or an explicit gap", async t => {
  const registered: string[] = [];
  installWindow(t);
  await install({registerTool: tool => { registered.push(tool.name); }});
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
  const unclassified = inventory.map(row => row[0] === "ReducedBatch" ? ["ReducedBatch", "", "", ""] as const : row);
  assert.throws(() => verifyMappings({wire: routes}, unclassified), /unclassified tool gap.*ReducedBatch/);
  const [first] = portable;
  assert(first);
  const {reply_root, ...withoutReply} = first;
  assert.throws(() => parseOperations(JSON.stringify([{...withoutReply, reply_rooot: reply_root}])),
    /unexpected wire operation fields/);
});

test("registered decimal budgets match request admission at the work cap", async t => {
  installWindow(t);
  const tools = new Map<string, Parameters<ModelContext["registerTool"]>[0]>();
  await install({registerTool: tool => { tools.set(tool.name, tool); }});
  const query = {source:"model Test {}",scenario:"A",property:"B"};
  const signal = AbortSignal.abort();
  const previousWorker = Object.getOwnPropertyDescriptor(globalThis, "Worker");
  let workers = 0;
  Object.defineProperty(globalThis, "Worker", {value: class { constructor() { workers++; } }, configurable: true});
  try {
    for (const [name, key, args] of [
      ["check","work_limit",query],
      ["replay","guard_work_limit",{source:query.source,trace:"{}",work_limit:"1",explain_fairness:true}],
      ["inspect_reduction","analysis_work_limit",{...query,work_limit:"1"}],
    ] as const) {
      const tool = tools.get("model_workbench_"+name);
      assert(tool);
      const properties = tool.inputSchema.properties;
      assert(Object.hasOwn(properties, key) && key in properties);
      const operand: unknown = Reflect.get(properties, key);
      assert(operand && typeof operand === "object" && "pattern" in operand && typeof operand.pattern === "string");
      const pattern = new RegExp(operand.pattern);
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
    if (previousWorker) Object.defineProperty(globalThis, "Worker", previousWorker);
    else Reflect.deleteProperty(globalThis, "Worker");
  }
});

import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFile} from "node:fs/promises";
import {pathToFileURL} from "node:url";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {ReplayToolArguments} from "@workbench/replay-tool-arguments";
import type {ResolveBundleToolArguments} from "@workbench/resolve-bundle-tool-arguments";
import type {VerifiedCheckToolArguments} from "@workbench/verified-check-tool-arguments";

type ToolArguments = {
  resolve_bundle: ResolveBundleToolArguments;
  check_verified: VerifiedCheckToolArguments;
  replay: ReplayToolArguments;
};

interface BrowserEngine {
  default(): Promise<unknown>;
  WorkbenchSession: new () => {execute(request: string): string; free(): void};
}

function payload(value: unknown): Record<string, unknown> {
  assert(value && typeof value === "object" && !Array.isArray(value), "Expected an object");
  return value as Record<string, unknown>;
}

// Edit the original fixture graph independently of the package's bundle reader.
function editableBundle(text: string) {
  const manifest = payload(JSON.parse(text));
  assert(Array.isArray(manifest["sources"]), "Missing fixture sources");
  const sources = (manifest["sources"] as unknown[]).map(row => {
    const source = payload(row);
    const {id,source: code,requires} = source;
    assert(typeof id === "string" && typeof code === "string" && Array.isArray(requires)
      && requires.every(dependency => typeof dependency === "string"), "Invalid fixture source");
    return {...source,id,source:code,requires:requires as string[]};
  });
  return {...manifest,sources};
}

// A change to a shared enum preserves both one-step failures but invalidates both old traces.
export async function checkBundle(page: Page,root: string) {
  const transport: unknown = await import(pathToFileURL(root+"/workbench/bundle-transport.js").href);
  assert(transport && typeof transport === "object" && "bundleReply" in transport && typeof transport.bundleReply === "function",
    "Missing packaged bundle transport");
  const {bundleReply} = transport;
  const manifest = await readFile(root+"/examples/rollback/releases.bundle.json","utf8");
  assert.equal(manifest,await readFile(new URL("../examples/rollback/releases.bundle.json",import.meta.url),"utf8"));
  const hash = (text: string) => createHash("sha256").update(text).digest("hex");
  async function invoke<Tool extends keyof ToolArguments>(tool: Tool, input: ToolArguments[Tool]) {
    const raw: unknown = await page.evaluate(async ({tool,input})=>{
      const api = document.modelContext;
      if (!api) throw Error("Missing WebMCP browser API");
      const selected = (await api.getTools()).find(t=>t.name==="model_workbench_"+tool);
      if (!selected) throw Error("Missing "+tool);
      const answer = await api.executeTool(selected,input);
      return typeof answer==="string" ? JSON.parse(answer) : answer;
    },{tool,input});
    return payload(raw);
  }
  const resolve = (bundle: string, entry = "deployment")=>invoke("resolve_bundle",{bundle,entry});
  const work_limit="5000000";
  for (const [entry,property,action] of [["deployment","StaysAtV1","upgrade"],["rollback","StaysAtV2","rollBack"]] as const) {
    let old: string | undefined;
    for (const bundle of [manifest,manifest.replace("V1, V2","V1, V2, V3")]) {
      const result = await resolve(bundle,entry);
      assert.equal(result["status"],"resolved");
      assert.equal(result["entry"],entry);
      assert.equal(result["bundle_sha256"],hash(bundle));
      const direct: unknown = await page.evaluate(async ({entry,bundle})=>{
        const path = "./pkg/engine.js";
        const engine = await import(path) as BrowserEngine;
        await engine.default();
        const session = new engine.WorkbenchSession();
        try {
          const frame: unknown = JSON.parse(session.execute(JSON.stringify({operation:"resolve_bundle",entry,bundle:JSON.parse(bundle)})));
          if (!frame || typeof frame !== "object" || !("report" in frame)) throw Error("Missing direct bundle report");
          return frame.report;
        } finally { session.free(); }
      },{entry,bundle});
      assert.deepEqual(result["report"],direct);
      const other = entry === "deployment" ? "rollback" : "deployment";
      const substituted = {
        execute: () => JSON.stringify({ok:true,report:direct}),
        presentation_sha256: () => undefined,
      };
      await assert.rejects(bundleReply(substituted,other,bundle,hash), /Bundle reply does not match the requested entry/);
      const source = payload(result["report"])["source"];
      assert(typeof source === "string", "Missing resolved source");
      assert.equal(result["source_sha256"],hash(source));
      const checked = await invoke("check_verified",{source,scenario:"Small",property,solver:"auto",work_limit});
      const trace = payload(checked["report"])["trace"];
      assert(typeof trace === "string", "Missing checked trace");
      const replay = await invoke("replay",{source,trace,work_limit});
      assert.equal(replay["status"],"valid_replay");
      const steps = payload(payload(replay["report"])["witness"])["steps"];
      assert(Array.isArray(steps), "Missing replay steps");
      assert.deepEqual((steps as unknown[]).map(step=>payload(step)["action"]),[action]);
      if (!old) {
        const edited = editableBundle(bundle);
        const unused = edited.sources.find(item=>item.id===other);
        const shared = edited.sources[0];
        assert(unused && shared, "Missing fixture dependencies");
        unused.source += " // unused";
        const unrelated = await resolve(JSON.stringify(edited),entry);
        assert.equal(unrelated["source_sha256"],result["source_sha256"]);
        assert.notEqual(unrelated["bundle_sha256"],result["bundle_sha256"]);
        const unrelatedSource = payload(unrelated["report"])["source"];
        assert(typeof unrelatedSource === "string", "Missing unrelated source");
        assert.equal((await invoke("replay",{source:unrelatedSource,trace,work_limit}))["status"],"valid_replay");
        shared.source += " // shared";
        const updated = await resolve(JSON.stringify(edited),entry);
        assert.notEqual(updated["source_sha256"],result["source_sha256"]);
        const updatedSource = payload(updated["report"])["source"];
        assert(typeof updatedSource === "string", "Missing changed source");
        assert.equal((await invoke("replay",{source:updatedSource,trace,work_limit}))["kind"],"invalid_replay");
      }
      if (old) assert.equal((await invoke("replay",{source,trace:old,work_limit}))["kind"],"invalid_replay");
      old=trace;
    }
  }
  const diamond = editableBundle(manifest);
  const deployment = diamond.sources[1];
  assert(deployment?.id === "deployment", "Missing fixture deployment");
  diamond.sources.push({id:"more",source:"model Extra { enum Extra { More } }",requires:["releases"]});
  deployment.requires.push("more");
  const combined = await resolve(JSON.stringify(diamond));
  assert.equal(combined["status"],"resolved");
  diamond.sources.reverse();
  deployment.requires.reverse();
  const reordered = await resolve(JSON.stringify(diamond));
  assert.equal(combined["source_sha256"],reordered["source_sha256"]);
  assert.notEqual(combined["bundle_sha256"],reordered["bundle_sha256"]);
  for (const bundle of [manifest.replace('"schema"', '"schema":"bad","schema"'),
      manifest.replace('"releases"', '"releases","id":"releases"'),
      manifest.replace('"requires": []','"requires": ["deployment"]')]) {
    const answer=await resolve(bundle);
    assert.equal(answer["status"],"diagnostic");
    assert.equal(answer["bundle_sha256"],hash(bundle));
    assert(!Object.hasOwn(answer,"source_sha256"));
  }
  assert.equal((await resolve(manifest,"missing"))["status"],"diagnostic");
  assert.equal((await resolve(manifest+', "source":"x"'))["status"],"invalid_input");
  assert.equal((await resolve(manifest.replace("var running","// "+"x".repeat(66000)+"\\n  var running")))["status"],"output_limit");
}

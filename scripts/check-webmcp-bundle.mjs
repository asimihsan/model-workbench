import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFile} from "node:fs/promises";
import {pathToFileURL} from "node:url";

// A change to a shared enum preserves both one-step failures but invalidates both old traces.
export async function checkBundle(page,root) {
  const {bundleReply} = await import(pathToFileURL(root+"/workbench/bundle-transport.js"));
  const manifest = await readFile(root+"/examples/rollback/releases.bundle.json","utf8");
  assert.equal(manifest,await readFile(new URL("../examples/rollback/releases.bundle.json",import.meta.url),"utf8"));
  const hash = text => createHash("sha256").update(text).digest("hex");
  const invoke = (tool,input) => page.evaluate(async ({tool,input})=>{
    const api = document.modelContext;
    const selected = (await api.getTools()).find(t=>t.name==="model_workbench_"+tool);
    if (!selected) throw Error("Missing "+tool);
    const answer = await api.executeTool(selected,input);
    return typeof answer==="string" ? JSON.parse(answer) : answer;
  },{tool,input});
  const resolve = (bundle,entry="deployment")=>invoke("resolve_bundle",{bundle,entry});
  const work_limit="5000000";
  for (const [entry,property,action] of [["deployment","StaysAtV1","upgrade"],["rollback","StaysAtV2","rollBack"]]) {
    let old;
    for (const bundle of [manifest,manifest.replace("V1, V2","V1, V2, V3")]) {
      const result = await resolve(bundle,entry);
      assert.equal(result.status,"resolved");
      assert.equal(result.entry,entry);
      assert.equal(result.bundle_sha256,hash(bundle));
      const direct = await page.evaluate(async ({entry,bundle})=>{
        const engine = await import("./pkg/engine.js");
        await engine.default();
        const session = new engine.WorkbenchSession();
        try {
          return JSON.parse(session.execute(JSON.stringify({operation:"resolve_bundle",entry,bundle:JSON.parse(bundle)}))).report;
        } finally { session.free(); }
      },{entry,bundle});
      assert.deepEqual(result.report,direct);
      const other = entry === "deployment" ? "rollback" : "deployment";
      const substituted = {
        execute: () => JSON.stringify({ok:true,report:direct}),
        presentation_sha256: () => undefined,
      };
      await assert.rejects(bundleReply(substituted,other,bundle,hash), /Bundle reply does not match the requested entry/);
      const source = result.report.source;
      assert.equal(result.source_sha256,hash(source));
      const checked = await invoke("check_verified",{source,scenario:"Small",property,solver:"auto",work_limit});
      const trace = checked.report.trace;
      const replay = await invoke("replay",{source,trace,work_limit});
      assert.equal(replay.status,"valid_replay");
      assert.deepEqual(replay.report.witness.steps.map(step=>step.action),[action]);
      if (!old) {
        const edited = JSON.parse(bundle);
        edited.sources.find(item=>item.id===other).source += " // unused";
        const unrelated = await resolve(JSON.stringify(edited),entry);
        assert.equal(unrelated.source_sha256,result.source_sha256);
        assert.notEqual(unrelated.bundle_sha256,result.bundle_sha256);
        assert.equal((await invoke("replay",{source:unrelated.report.source,trace,work_limit})).status,"valid_replay");
        edited.sources[0].source += " // shared";
        const updated = await resolve(JSON.stringify(edited),entry);
        assert.notEqual(updated.source_sha256,result.source_sha256);
        assert.equal((await invoke("replay",{source:updated.report.source,trace,work_limit})).kind,"invalid_replay");
      }
      if (old) assert.equal((await invoke("replay",{source,trace:old,work_limit})).kind,"invalid_replay");
      old=trace;
    }
  }
  const diamond = JSON.parse(manifest);
  diamond.sources.push({id:"more",source:"model Extra { enum Extra { More } }",requires:["releases"]});
  diamond.sources[1].requires.push("more");
  const combined = await resolve(JSON.stringify(diamond));
  assert.equal(combined.status,"resolved");
  diamond.sources.reverse();
  diamond.sources.find(item=>item.id==="deployment").requires.reverse();
  const reordered = await resolve(JSON.stringify(diamond));
  assert.equal(combined.source_sha256,reordered.source_sha256);
  assert.notEqual(combined.bundle_sha256,reordered.bundle_sha256);
  for (const bundle of [manifest.replace('"schema"', '"schema":"bad","schema"'),
      manifest.replace('"releases"', '"releases","id":"releases"'),
      manifest.replace('"requires": []','"requires": ["deployment"]')]) {
    const answer=await resolve(bundle);
    assert.equal(answer.status,"diagnostic");
    assert.equal(answer.bundle_sha256,hash(bundle));
    assert(!Object.hasOwn(answer,"source_sha256"));
  }
  assert.equal((await resolve(manifest,"missing")).status,"diagnostic");
  assert.equal((await resolve(manifest+', "source":"x"')).status,"invalid_input");
  assert.equal((await resolve(manifest.replace("var running","// "+"x".repeat(66000)+"\\n  var running"))).status,"output_limit");
}

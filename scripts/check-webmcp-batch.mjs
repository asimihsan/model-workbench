import assert from "node:assert/strict";
import {createHash} from "node:crypto";

export async function checkBatch(page, source) {
  const answers = await page.evaluate(async source => {
    const api = document.modelContext;
    const tools = await api.getTools();
    async function invoke(name,args) {
      const result = await api.executeTool(tools.find(t=>t.name==="model_workbench_"+name),args);
      return typeof result === "string" ? JSON.parse(result) : result;
    }
    const run = (work_limit,solver="auto",model=source) =>
      invoke("check_all",{source:model,work_limit,solver});
    const batch = await run("1250000");
    const engine = await import("./pkg/engine.js");
    await engine.default();
    for (const {query,report} of batch.rows ?? []) {
      const {scenario,property} = query;
      const single = new engine.WorkbenchSession();
      try {
        const direct = JSON.parse(single.execute(JSON.stringify({operation:"check_verified",
          source,scenario,property,solver:"auto",options:{work_limit:"1250000"}})));
        if (!direct.ok || JSON.stringify(direct.report)!==JSON.stringify(report))
          throw Error("Batch disagrees with independent WASM session");
      } finally { single.free(); }
    }
    const trace = batch.rows?.at(-1)?.report.trace;
    const replay = trace && await invoke("replay",{source,trace,work_limit:"1250000"});
    const many = count => source.slice(0,source.indexOf("  find reachable")) +
      Array.from({length:count},(_,i)=>`scenario F${i} extends fifo {}\ncheck ConvergedWhenQuiescent in F${i}\n`).join("")+"}";
    const mixed = await run("100000","owned",source.replace("predicate Quiescent",
      "predicate Possible = true\n  predicate Quiescent").replace("find reachable Quiescent in reorderable","find instance Possible in reorderable"));
    return {batch,replay,mixed,empty:await run("1","auto",many(0)),
      maximum:await run("0","owned",many(32)),large:await run("1","auto",many(33)),
      crowded:await run("150000","auto",many(32).replaceAll(/F(\d+) extends fifo/g,"F$1 extends reorderable")),
      over:await run("1250001"),zero:await run("0"),
      unsupported:await run("1000","owned"),broken:await run("1","auto","model {")};
  },source);
  const {batch,replay,over,zero,unsupported,broken} = answers;
  assert.equal(answers.mixed.status,"incomplete");
  assert.deepEqual(answers.mixed.rows.map(r=>r.status),["diagnostic","checked","diagnostic","diagnostic"]);
  assert.equal(answers.empty.status,"no_queries");
  assert.equal(answers.maximum.rows?.length,32);
  assert.equal(answers.large.status,"batch_limit");
  assert.equal(answers.crowded.status,"output_limit");
  assert(!("rows" in answers.crowded));
  assert.equal(batch.status,"checked");
  assert.equal(batch.source_sha256,createHash("sha256").update(source).digest("hex"));
  assert.deepEqual(batch.rows.map(r=>[r.query.scenario,r.query.property,r.report.result.verdict]),[
    ["fifo","Quiescent","found"],["reorderable","Quiescent","found"],
    ["fifo","ConvergedWhenQuiescent","holds"],["reorderable","ConvergedWhenQuiescent","violation"]
  ]);
  assert.equal(replay.status,"valid_replay");
  assert.equal(over.status,"batch_limit");
  assert.equal(over.count,4);
  assert(!("rows" in over));
  assert.equal(zero.status,"incomplete");
  assert.deepEqual(zero.rows.map(r=>r.status),Array(4).fill("cutoff"));
  assert.equal(unsupported.status,"incomplete");
  assert.deepEqual(unsupported.rows.map(r=>r.status),Array(4).fill("diagnostic"));
  assert.equal(broken.status,"diagnostic");
  assert(!("rows" in broken));
}

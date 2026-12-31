import assert from "node:assert/strict";
import {createHash} from "node:crypto";

export async function checkBatch(page, source, {owned = true} = {}) {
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
    const select = (filters,model=source,work_limit="1250000") =>
      invoke("check_all",{source:model,solver:"auto",work_limit,...filters});
    const both = {scenarios:["reorderable","fifo"],properties:["ConvergedWhenQuiescent","Quiescent"]};
    const sparse = source.replace("find reachable Quiescent in reorderable","");
    const extended = source.replace("invariant ConvergedWhenQuiescent",
      "invariant Defined = true\n  invariant ConvergedWhenQuiescent")
      .replace(/}\s*$/, "  check Defined in reorderable expect holds\n}");
    const pair = {scenarios:["reorderable"],properties:["Defined","ConvergedWhenQuiescent"]};
    const grouped = await select(pair,extended,"2500000");
    const independent = await select({...pair,share_safety:false},extended,"2500000");
    const failure = grouped.rows?.[0]?.report;
    const pinned = failure && await invoke("check_verified",{source:extended,scenario:"reorderable",
      property:"ConvergedWhenQuiescent",instance:failure.instance_artifact,work_limit:"2500000",solver:"auto"});
    const replayed = failure && await invoke("replay",{source:extended,trace:failure.trace,work_limit:"2500000"});
    // Cross the eight-query boundary. A partial expression on one edge
    // must leave later verdicts and the diagnostic location intact.
    const names = Array.from({length:10},(_,i)=>"Guarantee"+i);
    const declarations = names.map((name,i)=>i===1
      ? "action invariant "+name+" = head(pending') == Upgrade"
      : "invariant "+name+" = "+(i!==8)).join("\n");
    const checks = names.map(name=>"check "+name+" in reorderable").join("\n");
    const ten = source.slice(0,source.indexOf("  find reachable"))
      .replace("invariant Converged",declarations+"\ninvariant Converged")+checks+"\n}";
    const compare = share_safety => invoke("check_all",{source:ten,solver:"exhaustive",work_limit:"50000",share_safety});
    // Five long witnesses exceed the aggregate WASM row buffer before
    // the tool applies its own smaller response limit.
    const largeNames = names.slice(0,5);
    const huge = "model Counter { var x: Seq<Bool, 8> init { x == [] } action "+"a".repeat(120000)+
      "() when length(x) < 8 { x := append(x, true) }\n"+
      largeNames.map(n=>"invariant "+n+" = not (length(x) == 8)").join("\n")+"\nscenario S {}\n"+
      largeNames.map(n=>"check "+n+" in S").join("\n")+"\n}";
    return {batch,replay,mixed,grouped,independent,pinned,replayed,
      overflow:await select({},huge,"50000"),
      overflowSeparate:await select({share_safety:false},huge,"50000"),
      tenShared:await compare(true),tenSeparate:await compare(false),
      groupedZero:await select(pair,extended,"0"),
      independentZero:await select({...pair,share_safety:false},extended,"0"),
      reordered:await select(both), sparse:await select(both,sparse),
      scenario:await select({scenarios:["fifo"]},source,"2500000"),
      property:await select({properties:["ConvergedWhenQuiescent"]}),
      unknown:await select({scenarios:["fifo","unknown"]}),
      excluded:await select({scenarios:["fifo","reorderable"],properties:["Quiescent"]},sparse),
      budget:await select({properties:["Quiescent"]},source,"2500001"),
      last:await select({scenarios:["F32"]},many(33),"5000000"),
      empty:await run("1","auto",many(0)),
      maximum:await run("0","owned",many(32)),large:await run("1","auto",many(33)),
      crowded:await run("150000","auto",many(32).replaceAll(/F(\d+) extends fifo/g,"F$1 extends reorderable")),
      over:await run("1250001"),zero:await run("0"),
      unsupported:await run("1000","owned"),broken:await run("1","auto","model {")};
  },source);
  const {batch,replay,over,zero,unsupported,broken} = answers;
  const {grouped,independent,pinned,replayed,groupedZero,independentZero} = answers;
  assert.equal(grouped.status,"checked",JSON.stringify(grouped).slice(0,300));
  assert.equal(grouped.share_safety_requested,true);
  assert.equal(grouped.shared_groups,"1");
  assert.equal(independent.share_safety_requested,false);
  assert.equal(independent.shared_groups,"0");
  assert.deepEqual(grouped.rows,independent.rows);
  assert.deepEqual(grouped.rows.map(r=>r.report.result.verdict),["violation","holds"]);
  assert.equal(pinned.report.result.solver.reason,"pinned_configuration");
  assert.equal(pinned.report.result.verdict,"violation");
  assert.equal(replayed.status,"valid_replay");
  assert.equal(groupedZero.status,"incomplete");
  assert.deepEqual(groupedZero.rows,independentZero.rows);
  assert.deepEqual(groupedZero.rows.map(r=>r.status),["cutoff","cutoff"]);
  for (const result of [answers.overflow,answers.overflowSeparate]) {
    assert.equal(result.status,"output_limit");
    assert(!("rows" in result));
  }
  assert.equal(answers.tenShared.status,"incomplete");
  assert.equal(answers.tenShared.shared_groups,"2");
  assert.deepEqual(answers.tenShared.rows,answers.tenSeparate.rows);
  assert.equal(answers.tenShared.rows[1].kind,"evaluation");
  assert.equal(answers.tenShared.rows[8].report.result.verdict,"violation");
  assert.equal(answers.tenShared.rows[9].report.result.verdict,"holds");
  assert(!("selection" in batch));
  assert.deepEqual(answers.reordered.rows,batch.rows);
  assert.deepEqual(answers.reordered.selection.indices,[0,1,2,3]);
  assert.equal(answers.reordered.selection.missing_combinations,"0");
  assert.equal(answers.sparse.selection.missing_combinations,"1");
  assert.deepEqual(answers.sparse.rows.map(r=>r.query),[0,2,3].map(i=>batch.rows[i].query));
  assert.deepEqual(answers.property.rows,batch.rows.slice(2));
  assert.deepEqual(answers.scenario.selection.indices,[0,2]);
  assert.equal(answers.scenario.status,"checked");
  assert.equal(answers.budget.status,"batch_limit");
  assert.equal(answers.budget.count,2);
  assert.equal(answers.last.status,"checked");
  assert.deepEqual(answers.last.selection.indices,[32]);
  assert.equal(answers.last.rows[0].query.scenario,"F32");
  for (const invalid of [answers.unknown,answers.excluded]) {
    assert.equal(invalid.status,"diagnostic");
    assert(!("rows" in invalid));
  }
  assert.equal(answers.mixed.status,"incomplete");
  assert.deepEqual(answers.mixed.rows.map(r=>r.status),
    ["diagnostic",owned ? "checked" : "diagnostic","diagnostic","diagnostic"]);
  if (!owned) assert.equal(answers.mixed.rows[1].kind,"unsupported");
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

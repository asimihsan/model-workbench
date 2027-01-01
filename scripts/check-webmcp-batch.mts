import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckRequest} from "@workbench/check-request";
import type {CheckAllToolArguments} from "@workbench/check-all-tool-arguments";
import type {ReplayToolArguments} from "@workbench/replay-tool-arguments";
import type {VerifiedCheckToolArguments} from "@workbench/verified-check-tool-arguments";

type ToolArguments = {
  check_all: CheckAllToolArguments;
  check_verified: VerifiedCheckToolArguments;
  replay: ReplayToolArguments;
};
type BatchFilters = Pick<CheckAllToolArguments,"scenarios" | "properties" | "share_safety">;
type VerifiedCheck = Extract<CheckRequest, {operation: "check_verified"}>;

interface BrowserEngine {
  default(): Promise<unknown>;
  WorkbenchSession: new () => {execute(request: string): string; free(): void};
}

function fields(value: unknown): Record<string, unknown> {
  assert(value && typeof value === "object" && !Array.isArray(value), "Expected a batch result object");
  return value as Record<string, unknown>;
}

function rows(answer: Record<string, unknown>) {
  const list = answer["rows"];
  assert(Array.isArray(list), "Missing batch rows");
  return (list as unknown[]).map(fields);
}

function verdict(row: Record<string, unknown> | undefined) {
  return fields(fields(row?.["report"])["result"])["verdict"];
}

export async function checkBatch(page: Page, source: string, {owned = true} = {}) {
  const answers = await page.evaluate(async source => {
    const api = document.modelContext;
    if (!api) throw Error("Missing WebMCP browser API");
    const tools = await api.getTools();
    function record(value: unknown): Record<string, unknown> {
      if (!value || typeof value !== "object" || Array.isArray(value)) throw Error("Invalid batch response");
      return value as Record<string, unknown>;
    }
    const invoke = async <Tool extends keyof ToolArguments>(name: Tool,args: ToolArguments[Tool]) => {
      const tool=tools.find(t=>t.name==="model_workbench_"+name);
      if (!tool) throw Error("Missing "+name+" tool");
      const raw=await api.executeTool(tool,args);
      return record(typeof raw === "string" ? JSON.parse(raw) : raw);
    };
    const run = (work_limit: string,solver: NonNullable<CheckAllToolArguments["solver"]> = "auto",model=source) =>
      invoke("check_all",{source:model,work_limit,solver});
    const batch = await run("1250000");
    const path = "./pkg/engine.js";
    const engine = await import(path) as BrowserEngine;
    await engine.default();
    function checkedReport(row: unknown) {
      return record(record(row)["report"]);
    }
    const batchRows = batch["rows"];
    if (!Array.isArray(batchRows)) throw Error("Missing batch rows");
    for (const row of batchRows as unknown[]) {
      const {query,report} = record(row);
      const {scenario,property} = record(query);
      if (typeof scenario !== "string" || typeof property !== "string") throw Error("Missing batch query");
      const request = {operation:"check_verified",source,scenario,property,solver:"auto",options:{work_limit:"1250000"}} satisfies VerifiedCheck;
      const single = new engine.WorkbenchSession();
      try {
        const direct = record(JSON.parse(single.execute(JSON.stringify(request))));
        if (!direct["ok"] || JSON.stringify(direct["report"])!==JSON.stringify(report))
          throw Error("Batch disagrees with independent WASM session");
      } finally { single.free(); }
    }
    const trace = checkedReport(batchRows.at(-1))["trace"];
    if (typeof trace !== "string") throw Error("Missing batch trace");
    const replay = await invoke("replay",{source,trace,work_limit:"1250000"});
    const many = (count: number) => source.slice(0,source.indexOf("  find reachable")) +
      Array.from({length:count},(_,i)=>`scenario F${i} extends fifo {}\ncheck ConvergedWhenQuiescent in F${i}\n`).join("")+"}";
    const mixed = await run("100000","owned",source.replace("predicate Quiescent",
      "predicate Possible = true\n  predicate Quiescent").replace("find reachable Quiescent in reorderable","find instance Possible in reorderable"));
    const select = (filters: BatchFilters,model=source,work_limit="1250000") =>
      invoke("check_all",{source:model,solver:"auto",work_limit,...filters});
    const both = {scenarios:["reorderable","fifo"],properties:["ConvergedWhenQuiescent","Quiescent"]} satisfies BatchFilters;
    const sparse = source.replace("find reachable Quiescent in reorderable","");
    const extended = source.replace("invariant ConvergedWhenQuiescent",
      "invariant Defined = true\n  invariant ConvergedWhenQuiescent")
      .replace(/}\s*$/, "  check Defined in reorderable expect holds\n}");
    const pair = {scenarios:["reorderable"],properties:["Defined","ConvergedWhenQuiescent"]} satisfies BatchFilters;
    const grouped = await select(pair,extended,"2500000");
    const independent = await select({...pair,share_safety:false},extended,"2500000");
    const groupedRows = grouped["rows"];
    if (!Array.isArray(groupedRows)) throw Error("Missing grouped rows");
    const failure = checkedReport(groupedRows[0]);
    const instance = failure["instance_artifact"];
    const failureTrace = failure["trace"];
    if (typeof instance !== "string" || typeof failureTrace !== "string") throw Error("Missing grouped artifacts");
    const pinned = await invoke("check_verified",{source:extended,scenario:"reorderable",
      property:"ConvergedWhenQuiescent",instance,work_limit:"2500000",solver:"auto"});
    const replayed = await invoke("replay",{source:extended,trace:failureTrace,work_limit:"2500000"});
    // Cross the eight-query boundary. A partial expression on one edge
    // must leave later verdicts and the diagnostic location intact.
    const names = Array.from({length:10},(_,i)=>"Guarantee"+i);
    const declarations = names.map((name,i)=>i===1
      ? "action invariant "+name+" = head(pending') == Upgrade"
      : "invariant "+name+" = "+(i!==8)).join("\n");
    const checks = names.map(name=>"check "+name+" in reorderable").join("\n");
    const ten = source.slice(0,source.indexOf("  find reachable"))
      .replace("invariant Converged",declarations+"\ninvariant Converged")+checks+"\n}";
    const compare = (share_safety: boolean) => invoke("check_all",{source:ten,solver:"exhaustive",work_limit:"50000",share_safety});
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
  assert.equal(grouped["status"],"checked",JSON.stringify(grouped).slice(0,300));
  assert.equal(grouped["share_safety_requested"],true);
  assert.equal(grouped["shared_groups"],"1");
  assert.equal(independent["share_safety_requested"],false);
  assert.equal(independent["shared_groups"],"0");
  assert.deepEqual(rows(grouped),rows(independent));
  assert.deepEqual(rows(grouped).map(verdict),["violation","holds"]);
  const pinnedResult = fields(fields(pinned["report"])["result"]);
  assert.equal(fields(pinnedResult["solver"])["reason"],"pinned_configuration");
  assert.equal(pinnedResult["verdict"],"violation");
  assert.equal(replayed["status"],"valid_replay");
  assert.equal(groupedZero["status"],"incomplete");
  assert.deepEqual(rows(groupedZero),rows(independentZero));
  assert.deepEqual(rows(groupedZero).map(r=>r["status"]),["cutoff","cutoff"]);
  for (const result of [answers.overflow,answers.overflowSeparate]) {
    assert.equal(result["status"],"output_limit");
    assert(!("rows" in result));
  }
  assert.equal(answers.tenShared["status"],"incomplete");
  assert.equal(answers.tenShared["shared_groups"],"2");
  const tenRows = rows(answers.tenShared);
  assert.deepEqual(tenRows,rows(answers.tenSeparate));
  assert.equal(tenRows[1]?.["kind"],"evaluation");
  assert.equal(verdict(tenRows[8]),"violation");
  assert.equal(verdict(tenRows[9]),"holds");
  const batchRows = rows(batch);
  assert(!("selection" in batch));
  assert.deepEqual(rows(answers.reordered),batchRows);
  assert.deepEqual(fields(answers.reordered["selection"])["indices"],[0,1,2,3]);
  assert.equal(fields(answers.reordered["selection"])["missing_combinations"],"0");
  assert.equal(fields(answers.sparse["selection"])["missing_combinations"],"1");
  assert.deepEqual(rows(answers.sparse).map(r=>r["query"]),[0,2,3].map(i=>batchRows[i]?.["query"]));
  assert.deepEqual(rows(answers.property),batchRows.slice(2));
  assert.deepEqual(fields(answers.scenario["selection"])["indices"],[0,2]);
  assert.equal(answers.scenario["status"],"checked");
  assert.equal(answers.budget["status"],"batch_limit");
  assert.equal(answers.budget["count"],2);
  assert.equal(answers.last["status"],"checked");
  assert.deepEqual(fields(answers.last["selection"])["indices"],[32]);
  assert.equal(fields(rows(answers.last)[0]?.["query"])["scenario"],"F32");
  for (const invalid of [answers.unknown,answers.excluded]) {
    assert.equal(invalid["status"],"diagnostic");
    assert(!("rows" in invalid));
  }
  assert.equal(answers.mixed["status"],"incomplete");
  const mixedRows = rows(answers.mixed);
  assert.deepEqual(mixedRows.map(r=>r["status"]),
    ["diagnostic",owned ? "checked" : "diagnostic","diagnostic","diagnostic"]);
  if (!owned) assert.equal(mixedRows[1]?.["kind"],"unsupported");
  assert.equal(answers.empty["status"],"no_queries");
  assert.equal(rows(answers.maximum).length,32);
  assert.equal(answers.large["status"],"batch_limit");
  assert.equal(answers.crowded["status"],"output_limit");
  assert(!("rows" in answers.crowded));
  assert.equal(batch["status"],"checked");
  assert.equal(batch["source_sha256"],createHash("sha256").update(source).digest("hex"));
  assert.deepEqual(batchRows.map(row=>{
    const query = fields(row["query"]);
    return [query["scenario"],query["property"],verdict(row)];
  }),[
    ["fifo","Quiescent","found"],["reorderable","Quiescent","found"],
    ["fifo","ConvergedWhenQuiescent","holds"],["reorderable","ConvergedWhenQuiescent","violation"]
  ]);
  assert.equal(replay["status"],"valid_replay");
  assert.equal(over["status"],"batch_limit");
  assert.equal(over["count"],4);
  assert(!("rows" in over));
  assert.equal(zero["status"],"incomplete");
  assert.deepEqual(rows(zero).map(r=>r["status"]),Array(4).fill("cutoff"));
  assert.equal(unsupported["status"],"incomplete");
  assert.deepEqual(rows(unsupported).map(r=>r["status"]),Array(4).fill("diagnostic"));
  assert.equal(broken["status"],"diagnostic");
  assert(!("rows" in broken));
}

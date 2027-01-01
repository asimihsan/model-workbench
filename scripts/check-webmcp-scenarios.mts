import assert from "node:assert/strict";
import type {Page, Route} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckAllToolArguments} from "@workbench/check-all-tool-arguments";
import type {CompareScenariosToolArguments} from "@workbench/compare-scenarios-tool-arguments";
import type {ReplayToolArguments} from "@workbench/replay-tool-arguments";
import type {VerifiedCheckToolArguments} from "@workbench/verified-check-tool-arguments";

type ToolArguments = {
  compare_scenarios: CompareScenariosToolArguments;
  replay: ReplayToolArguments;
};

type DriftCase =
  | ["check_verified", VerifiedCheckToolArguments]
  | ["check_all", CheckAllToolArguments]
  | ["compare_scenarios", CompareScenariosToolArguments];

function fields(value: unknown): Record<string, unknown> {
  assert(value && typeof value === "object" && !Array.isArray(value), "Expected a scenario result object");
  return value as Record<string, unknown>;
}

function rows(answer: Record<string, unknown>) {
  const rows = answer["rows"];
  assert(Array.isArray(rows), "Missing scenario rows");
  return (rows as unknown[]).map(fields);
}

export async function checkScenarios(page: Page,source: string) {
  const answers=await page.evaluate(async source=>{
    const api=document.modelContext;
    if (!api) throw Error("Missing WebMCP browser API");
    const tools=await api.getTools();
    function record(value: unknown): value is Record<string, unknown> {
      return !!value && typeof value === "object" && !Array.isArray(value);
    }
    const invoke = async <Tool extends keyof ToolArguments>(name: Tool,args: ToolArguments[Tool]) => {
      const tool=tools.find(t=>t.name==="model_workbench_"+name);
      if (!tool) throw Error("Missing "+name+" tool");
      const raw=await api.executeTool(tool,args);
      const result: unknown = typeof raw==="string"?JSON.parse(raw):raw;
      if (!record(result) || typeof result["status"] !== "string") throw Error("Invalid "+name+" answer");
      return result;
    };
    const args={source,property:"ConvergedWhenQuiescent",scenarios:["reorderable","fifo"],
      solver:"auto",work_limit:"2500000"} satisfies CompareScenariosToolArguments;
    const compare=(patch: Partial<CompareScenariosToolArguments>)=>invoke("compare_scenarios",{...args,...patch});
    const pair=await compare({});
    // An adapter must not reverse the question or hide a binding change.
    const Native=Worker;
    for (const field of ["baseline","changes"]) {
      let edited=false;
      window.Worker=class extends Native {
        constructor(...args: ConstructorParameters<typeof Worker>) {
          super(...args);
          if (field==="changes") this.addEventListener("message",({data}: MessageEvent<unknown>)=>{
            if (!record(data) || !Array.isArray(data["rows"])) return;
            const row: unknown = data["rows"][1];
            const changes = record(row) ? row["changes"] : undefined;
            if (record(changes) && Array.isArray(changes["bindings"]) && changes["bindings"][0]==="order") {
              changes["bindings"]=[];
              edited=true;
            }
          });
        }
        postMessage(input: unknown) {
          if (field==="baseline" && record(input) && input["operation"]==="compare_scenarios" &&
              Array.isArray(input["scenarios"])) {
            input["scenarios"].reverse();
            edited=true;
          }
          return Reflect.apply(Native.prototype.postMessage,this,arguments);
        }
      };
      try {
        if ((await compare({}))["status"]!=="execution_error" || !edited)
          throw Error("Missing scenario substitution control: "+field);
      } finally {window.Worker=Native;}
    }
    const model=`model Delivery {
      const enabled: Bool
      var done: Bool
      init { not done }
      action finish() when enabled and not done { done := true }
      invariant Pending = not done
      scenario Free {}
      scenario On extends Free { bind enabled = true }
      scenario Off extends Free { bind enabled = false }
      check Pending in Free
      check Pending in On
      check Pending in Off
    }`;
    const pairRows = pair["rows"];
    const first: unknown = Array.isArray(pairRows) ? pairRows[0] : undefined;
    const report = record(first) ? first["report"] : undefined;
    const trace = record(report) ? report["trace"] : undefined;
    if (typeof trace !== "string") throw Error("Missing scenario replay trace");
    const replay=await invoke("replay",{source,trace,work_limit:args.work_limit});
    const many: CompareScenariosToolArguments["scenarios"] = [
      "Copy0","Copy1",...Array.from({length:30},(_,i)=>"Copy"+(i+2)),
    ];
    const [firstScenario,secondScenario] = many;
    const repeated=source.slice(0,source.indexOf("  find reachable"))+
      many.map(name=>"scenario "+name+" extends reorderable {}\ncheck ConvergedWhenQuiescent in "+name+"\n").join("")+"}";
    return {pair,replay,
      crowded:await compare({source:repeated,scenarios:many,work_limit:"150000"}),
      identical:await compare({source:repeated,scenarios:[firstScenario,secondScenario]}),
      missing:await compare({scenarios:["fifo","unknown","reorderable"],work_limit:"100000"}),
      inverse:await compare({scenarios:["fifo","reorderable"]}),
      changed:await compare({source:source.replace("scope Device = {bus}","scope Device = {bus, car}")
        .replace("bind order = Reorderable","scope Device = {bus} bind order = Reorderable")}),
      free:await compare({source:model,scenarios:["Free","On","Off"],property:"Pending",work_limit:"100000"}),
      unknown:await compare({scenarios:["missing","fifo","reorderable"],work_limit:"100000"}),
      zero:await compare({work_limit:"0"}),over:await compare({work_limit:"2500001"})};
  },source);
  const {pair,inverse,changed,free,unknown,zero,over,replay}=answers;
  const verdict = (row: Record<string, unknown>) => fields(fields(row["report"])["result"])["verdict"];
  assert.equal(answers.crowded["status"],"output_limit");
  assert(!("rows" in answers.crowded));
  assert.deepEqual(rows(answers.identical)[1]?.["changes"],{scope:[],bindings:[]});
  assert.equal(answers.missing["status"],"incomplete");
  assert.equal(rows(answers.missing)[1]?.["changes"],null);
  assert.deepEqual(fields(rows(answers.missing)[2]?.["changes"])["bindings"],["order"]);
  assert.equal(pair["status"],"checked");
  assert.equal(pair["baseline"],"reorderable");
  assert.deepEqual(rows(pair).map(verdict),["violation","holds"]);
  assert.deepEqual(rows(pair).map(row=>row["changes"]),[{scope:[],bindings:[]},{scope:[],bindings:["order"]}]);
  assert.deepEqual(rows(inverse).map(row=>row["report"]),rows(pair).map(row=>row["report"]).reverse());
  assert.equal(replay["status"],"valid_replay");
  assert.deepEqual(fields(rows(changed)[1]?.["changes"])["scope"],["Device"]);
  assert.equal(free["status"],"checked");
  assert.deepEqual(rows(free).map(row=>fields(row["changes"])["bindings"]),[[],["enabled"],["enabled"]]);
  assert.deepEqual(rows(free).map(verdict),["violation","violation","holds"]);
  assert.equal(unknown["status"],"incomplete");
  assert.deepEqual(rows(unknown).map(row=>row["changes"]),[null,null,null]);
  assert.deepEqual(rows(unknown).map(row=>row["status"]),["diagnostic","checked","checked"]);
  assert.equal(zero["status"],"incomplete");
  assert.deepEqual(rows(zero).map(row=>row["status"]),["cutoff","cutoff"]);
  assert.deepEqual(fields(rows(zero)[1]?.["changes"])["bindings"],["order"]);
  assert.equal(over["status"],"batch_limit");
  assert(!("rows" in over));
}

// A hold has no trace to reveal a substituted fixed input. Keep the
// same query identity and change only the FIFO binding after WASM.
export async function checkScenarioDrift(page: Page,source: string) {
  const path="**/workbench/tool-worker.js";
  const corrupt=async (route: Route)=>{
    const worker=await route.fetch();
    await route.fulfill({response:worker,body:await worker.text()+`
      const executeOriginal = WorkbenchSession.prototype.execute;
      WorkbenchSession.prototype.execute = function(input) {
        const raw = executeOriginal.call(this,input);
        const row = JSON.parse(raw);
        if (row.report?.kind==="study_safety_batch_v1") {
          // An otherwise valid group with a false activation count.
          row.report.shared_groups="0";
          return JSON.stringify(row);
        }
        if (row.report?.result?.selection?.scenario!=="fifo") return raw;
        const binding=row.report.result.selection.bindings.find(b=>b.name==="order");
        if (binding?.value?.value?.name!=="Fifo") return raw;
        binding.value.value.name="Reorderable";
        return JSON.stringify(row);
      };`});
  };
  await page.context().route(path,corrupt);
  try {
    const accepted=await page.evaluate(async source=>{
      const api=document.modelContext;
      if (!api) throw Error("Missing WebMCP browser API");
      const tools=await api.getTools();
      const accepted=[];
      const solver = "auto", work_limit = "2000000";
      for (const [name,args] of [
        ["check_verified",{source,scenario:"fifo",property:"ConvergedWhenQuiescent",solver,work_limit}],
        ["check_all",{source,scenarios:["fifo"],properties:["ConvergedWhenQuiescent"],solver,work_limit}],
        ["check_all",{source:source.replace("invariant Converged","invariant Defined = true\ninvariant Converged")
          .replace(/}\s*$/, "check Defined in reorderable\n}"),
          scenarios:["reorderable"],properties:["ConvergedWhenQuiescent","Defined"],solver,work_limit}],
        ["compare_scenarios",{source,scenarios:["reorderable","fifo"],property:"ConvergedWhenQuiescent",solver,work_limit}]
      ] satisfies DriftCase[]) {
        const tool=tools.find(t=>t.name==="model_workbench_"+name);
        if (!tool) throw Error("Missing "+name+" tool");
        const raw=await api.executeTool(tool,args);
        const result: unknown = typeof raw==="string"?JSON.parse(raw):raw;
        if (!result || typeof result !== "object" || !("status" in result) || typeof result.status !== "string") {
          throw Error("Invalid "+name+" answer");
        }
        if (result.status!=="execution_error") {
          const last: unknown = "rows" in result && Array.isArray(result.rows) ? result.rows.at(-1) : undefined;
          const changes = last && typeof last === "object" && "changes" in last ? last.changes : undefined;
          accepted.push([name,result.status,changes]);
        }
      }
      return accepted;
    },source);
    assert.deepEqual(accepted,[]);
  } finally {await page.context().unroute(path,corrupt);}
}

import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckRequest} from "@workbench/check-request";
import type {CompareFairnessToolArguments} from "@workbench/compare-fairness-tool-arguments";
import type {FairnessRequest} from "@workbench/fairness-request";
import type {InspectFairnessToolArguments} from "@workbench/inspect-fairness-tool-arguments";
import type {RelaxFairnessToolArguments} from "@workbench/relax-fairness-tool-arguments";
import type {ReplayRequest} from "@workbench/replay-request";
import type {ReplayToolArguments} from "@workbench/replay-tool-arguments";
import type {VerifiedCheckToolArguments} from "@workbench/verified-check-tool-arguments";

type Call =
  | ["compare_fairness", CompareFairnessToolArguments]
  | ["relax_fairness", RelaxFairnessToolArguments]
  | ["inspect_fairness", InspectFairnessToolArguments]
  | ["check_verified", VerifiedCheckToolArguments]
  | ["replay", ReplayToolArguments];

interface BrowserEngine {
  default(): Promise<unknown>;
  WorkbenchSession: new () => {execute(request: string): string; free(): void};
}

interface Models {
  source: string;
  fair: string;
  outbox: string;
  printShop: string;
}

export async function checkFairnessReports(page: Page, models: Models) {
  await page.evaluate(async ({source,fair,outbox,printShop}) => {
    const api = document.modelContext;
    if (!api) throw Error("Missing WebMCP browser API");
    const tools = await api.getTools();
    const enginePath = "./pkg/engine.js";
    const engine = await import(enginePath) as BrowserEngine;
    await engine.default();
    const session = new engine.WorkbenchSession();

    function fields(value: unknown): Record<string, unknown> {
      if (!value || typeof value !== "object" || Array.isArray(value)) throw Error("Expected a fairness report object");
      return value as Record<string, unknown>;
    }
    function text(value: unknown): string {
      if (typeof value !== "string") throw Error("Expected a fairness report string");
      return value;
    }
    function items(value: unknown) {
      if (!Array.isArray(value)) throw Error("Missing fairness report rows");
      return (value as unknown[]).map(fields);
    }
    function directRequest(...[name,args]: Call): CheckRequest | FairnessRequest | ReplayRequest {
      if (name === "check_verified") {
        const {work_limit,...query} = args;
        return {operation:name,...query,options:{work_limit}};
      }
      if (name === "replay") return {operation:name,...args};
      if (name === "compare_fairness") return {operation:name,...args};
      if (name === "relax_fairness") return {operation:name,...args};
      return {operation:name,...args};
    }
    const invoke = async (...call: Call) => {
      const [name,args] = call;
      const tool = tools.find(t => t.name === "model_workbench_"+name);
      if (!tool) throw Error("Missing "+name+" tool");
      const result = await api.executeTool(tool,args);
      const answer = fields(typeof result === "string" ? JSON.parse(result) : result);
      const direct = fields(JSON.parse(session.execute(JSON.stringify(directRequest(...call)))));
      if (direct["ok"] ? JSON.stringify(direct["report"]) !== JSON.stringify(answer["report"])
                       : answer["status"] !== "diagnostic" || answer["kind"] !== fields(direct["error"])["kind"]) {
        throw Error(name+" diverged from direct WASM execution: "+answer["status"]);
      }
      const digest = await crypto.subtle.digest("SHA-256",new TextEncoder().encode(args.source));
      const hash = Array.from(new Uint8Array(digest),byte=>byte.toString(16).padStart(2,"0")).join("");
      if (answer["source_sha256"] !== hash) throw Error("Incorrect model identity");
      return answer;
    };
    const comparison = (answer: Record<string, unknown>) => fields(fields(answer["report"])["comparison"]);
    const relaxation = (answer: Record<string, unknown>) => fields(fields(answer["report"])["relaxation"]);

    try {
      const args = {source,scenario:"fifo",property:"ConvergedWhenQuiescent",work_limit:"5000000"};
      const inspect = {source:fair,scenario:"Strong",property:"NoStarvation",work_limit:"5000000"};
      const matrix={source:outbox,property:"EventuallyFulfilled",work_limit:"100000",
        scenarios:["WeakRelay","UnscheduledConsumer","ScheduledRelay"]} satisfies CompareFairnessToolArguments;
      const compared=await invoke("compare_fairness",matrix);
      const {rows,summary}=comparison(compared);
      if (compared["status"]!=="compared" || fields(fields(summary)["sufficient"])["ordinal"]!==2 ||
          items(rows).map(r=>fields(r["result"])["verdict"]).join()!=="violation,violation,holds") {
        throw Error("Wrong ordered fairness results");
      }
      const partial=await invoke("compare_fairness",{...matrix,reuse_graph:false,work_limit:text(fields(summary)["check_work"])});
      if(partial["status"]!=="incomplete" || fields(comparison(partial)["summary"])["comparison"]!=="complete" ||
          fields(items(comparison(partial)["rows"])[0]?.["evidence"])["status"]!=="unstarted") throw Error("Invented replay");
      const ranked=await invoke("compare_fairness",{...matrix,coordinates:[[0,1],[1,0],[1,1]]});
      if (items(comparison(ranked)["rows"]).map(r=>fields(r["setting"])["minimality"]).join()!=="violates,violates,minimal_among_listed") {
        throw Error("Incorrect listed minima");
      }
      const reversed={source:fair,property:"NoStarvation",scenarios:["Strong","Weak"],coordinates:[[1],[0]],work_limit:"100000"} satisfies
        CompareFairnessToolArguments;
      const full=await invoke("compare_fairness",reversed);
      const prefix=await invoke("compare_fairness",{...reversed,work_limit:text(items(comparison(full)["rows"])[0]?.["work"])});
      const setting=fields(items(comparison(prefix)["rows"])[0]?.["setting"]);
      if (setting["minimality"]!=="unresolved_predecessor" || fields(setting["predecessor"])["ordinal"]!==1) {
        throw Error("Unstarted predecessor cannot establish minimality");
      }
      const repeated=await invoke("compare_fairness",{...matrix,scenarios:["WeakRelay","WeakRelay"]});
      if(items(comparison(repeated)["rows"])[1]?.["ordinal"]!==1) throw Error("Collapsed repeated scenario");
      if((await invoke("compare_fairness",{...matrix,scenarios:["WeakRelay","SplitWrite"]}))["status"]!=="diagnostic") {
        throw Error("Mixed configurations");
      }

      const labeled={...inspect,scenario:"Weak",source:fair.replace(
        "assume all c in Client: weak_fair(release(c))","assume Unlock: all c in Client: strong_fair(release(c))")};
      const checked=await invoke("check_verified",{...labeled,solver:"auto"});
      const pin=text(fields(checked["report"])["instance_artifact"]);
      const pinned=await invoke("relax_fairness",{...labeled,instance:pin});
      const edits=items(relaxation(pinned)["rows"]).map(r=>fields(r["edit"])["operation"]);
      if(pinned["status"]!=="compared" || edits.join()!=="baseline,weaken,drop" ||
          relaxation(pinned)["unlabeled_untested"]!==1) throw Error("Lost pinned strong rule");
      const request={source:printShop,scenario:"RoutineInspection",property:"AllOrdersPrinted",work_limit:"5000000"};
      const result=await invoke("relax_fairness",request);
      const report=relaxation(result);
      const reportRows=items(report["rows"]);
      if (result["status"]!=="compared" ||
          reportRows.map(r=>fields(fields(r["assessment"])["result"])["verdict"]).join()!=="holds,violation,holds,violation" ||
          reportRows.slice(1).map(r=>fields(r["edit"])["label"]).join()!=="Warmup,BellHandling,LedgerInspection") {
        throw Error("Incorrect Print Shop relaxation");
      }
      const short=String(BigInt(text(report["check_work"]))+BigInt(text(report["verified_replay_work"]))-1n);
      const incomplete=await invoke("relax_fairness",{...request,work_limit:short});
      if (incomplete["status"]!=="incomplete" || relaxation(incomplete)["comparison"]!=="complete" ||
          relaxation(incomplete)["evidence"]!=="partial") throw Error("Missing relaxation replay cutoff");
      for(const [evidence_row,expected] of [[0,"no_violation"],[1,"pair"],[3,"replay_unavailable"],[63,"missing_row"]] as const) {
        const selection=await invoke("relax_fairness",{...request,work_limit:short,evidence_row});
        const {ordinal,artifact}=fields(fields(selection["report"])["selected_evidence"]);
        const selected=fields(artifact);
        if(ordinal!==evidence_row || selected["status"]!==expected ||
            JSON.stringify(relaxation(selection))!==JSON.stringify(relaxation(incomplete))) {
          throw Error("Selecting evidence changed the comparison");
        }
        if(expected==="pair"){
          const replay=await invoke("replay",{source:text(selected["source"]),trace:text(selected["trace"]),work_limit:request.work_limit});
          if(replay["status"]!=="valid_replay" || fields(fields(replay["report"])["lasso"])["loop_start"]!==1) {
            throw Error("Failed to replay the first scheduling change");
          }
        }
      }
      if ((await invoke("relax_fairness",args))["status"]!=="diagnostic") throw Error("Accepted non-temporal relaxation");

      const assumptionReply = await invoke("inspect_fairness",inspect);
      const {groups,obligations,work} = fields(fields(assumptionReply["report"])["assumptions"]);
      if (assumptionReply["status"] !== "inspected" || items(groups).length !== 2 || items(obligations).length !== 4 ||
          items(obligations).map(o=>text(o["strength"])+":"+text(o["action"])).join() !==
            "weak:release,weak:release,strong:acquire,strong:acquire" ||
          JSON.stringify(items(groups).map(g=>g["obligation_indices"])) !== "[[0,1],[2,3]]") {
        throw Error("Incorrect grounded assumptions");
      }
      if ((await invoke("inspect_fairness",{...inspect,work_limit:text(work)}))["status"] !== "inspected" ||
          (await invoke("inspect_fairness",{...inspect,work_limit:String(Number(work)-1)}))["kind"] !== "cutoff" ||
          (await invoke("inspect_fairness",args))["kind"] !== "unsupported") throw Error("Unverified assumption scope");
    } finally { session.free(); }
  },models);
}

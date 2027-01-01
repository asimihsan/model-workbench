import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckReducedSafetyToolArguments} from "@workbench/check-reduced-safety-tool-arguments";
import type {DescribeToolArguments} from "@workbench/describe-tool-arguments";
import type {InspectReductionToolArguments} from "@workbench/inspect-reduction-tool-arguments";
import type {ReductionRequest} from "@workbench/reduction-request";
import type {ReplayRequest} from "@workbench/replay-request";
import type {ReplayToolArguments} from "@workbench/replay-tool-arguments";

type Call =
  | ["describe", DescribeToolArguments]
  | ["check_reduced_safety", CheckReducedSafetyToolArguments]
  | ["inspect_reduction", InspectReductionToolArguments]
  | ["replay", ReplayToolArguments];

type Report = Record<string, unknown>;
type Mutation = (run: Report, report: Report, result: Report) => void | Promise<void>;

interface BrowserEngine {
  default(): Promise<unknown>;
  WorkbenchSession: new () => {execute(request: string): string; free(): void};
}

export async function checkReductionReports(page: Page, source: string, delivery: string) {
  await page.evaluate(async ({source,delivery}) => {
    const api = document.modelContext;
    if (!api) throw Error("Missing WebMCP browser API");
    const tools = await api.getTools();
    const enginePath = "./pkg/engine.js";
    const engine = await import(enginePath) as BrowserEngine;
    await engine.default();
    const session = new engine.WorkbenchSession();

    function fields(value: unknown): Report {
      if (!value || typeof value !== "object" || Array.isArray(value)) throw Error("Expected a reduction report object");
      return value as Report;
    }
    function text(value: unknown): string {
      if (typeof value !== "string") throw Error("Expected a reduction report string");
      return value;
    }
    function list(value: unknown): unknown[] {
      if (!Array.isArray(value)) throw Error("Expected reduction report rows");
      return value;
    }
    const hash=async (value: string)=>{
      const digest=await crypto.subtle.digest("SHA-256",new TextEncoder().encode(value));
      return Array.from(new Uint8Array(digest),byte=>byte.toString(16).padStart(2,"0")).join("");
    };

    function reductionRequest(operation: ReductionRequest["operation"], args: CheckReducedSafetyToolArguments | InspectReductionToolArguments): ReductionRequest {
      const {source,classes=[],...selection} = args;
      return {operation,source,request:{...selection,classes}};
    }
    const invoke = async (...[name,args]: Call) => {
      const tool = tools.find(t=>t.name==="model_workbench_"+name);
      if (!tool) throw Error("Missing "+name+" tool");
      const raw=await api.executeTool(tool,args);
      const answer=fields(typeof raw==="string"?JSON.parse(raw):raw);
      if (name === "describe") return answer;
      const request: ReductionRequest | ReplayRequest = name === "replay"
        ? {operation:name,...args} : reductionRequest(name,args);
      const direct=fields(JSON.parse(session.execute(JSON.stringify(request))));
      if (direct["ok"] ? JSON.stringify(direct["report"])!==JSON.stringify(answer["report"]) :
          answer["status"]!=="diagnostic" || answer["kind"]!==fields(direct["error"])["kind"]) {
        throw Error(name+" diverged from direct WASM execution: "+answer["status"]);
      }
      if (answer["source_sha256"] !== await hash(args.source)) throw Error("Incorrect model identity");
      return answer;
    };

    try {
      const args = {source,scenario:"fifo",property:"ConvergedWhenQuiescent",work_limit:"5000000"};
      const order = {source:delivery,scenario:"ScheduledRetry",property:"DeliveredAfterAcceptance",work_limit:"5000000"};
      const plan={source:"model Peers { enum Peer { A, B, C } var p: Peer var spare: Bool init { not spare } action pick(x: Peer) when true { p := x spare := not spare } invariant Same = p == p invariant NeverA = p != A scenario S {} check Same in S check NeverA in S }",
        scenario:"S",property:"Same",work_limit:"5000000",classes:[{sort:"Peer",members:["A","B"]}]} satisfies CheckReducedSafetyToolArguments;
      const choices=await invoke("describe",{source:plan.source,include_reduction_choices:true});
      if(JSON.stringify(choices["reduction_choices"])!=='{"Peer":["A","B","C"]}' ||
          "reduction_choices" in await invoke("describe",{source:plan.source})) throw Error("Wrong reduction inventory");
      const mixed=plan.source.replace("A, B, C","A, Pair(Bool), B, C");
      const full=await invoke("describe",{source:mixed,include_action_locations:true,
        include_reduction_choices:true,include_fairness_groups:true});
      if(full["status"]!=="declared" || JSON.stringify(full["reduction_choices"])!=='{"Peer":["A","B","C"]}' ||
          !list(fields(full["locations"])["declarations"]).length || JSON.stringify(full["fairness_groups"])!=="[null,null]") {
        throw Error("Lost reduction choices in combined description");
      }
      const large=plan.source.replace("A, B, C","A, B, C, "+
        Array.from({length:80},(_,i)=>"Peer"+i+"x".repeat(850)).join(", "));
      const limited=await invoke("describe",{source:large,include_reduction_choices:true});
      if(limited["status"]!=="output_limit" || "reduction_choices" in limited ||
          (await invoke("describe",{source:large}))["status"]!=="declared") {
        throw Error("Partial reduction inventory or compact retry failed");
      }
      for (const input of [args,plan]) {
        if ((await invoke("check_reduced_safety",input))["status"]!=="holds") throw Error("Expected reduced safety");
      }
      const broken={...args,scenario:"reorderable"};
      const failed=await invoke("check_reduced_safety",broken);
      const run=fields(failed["report"]);
      if (failed["status"]!=="violation" || (await invoke("replay",{source,trace:text(run["trace"]),
          work_limit:args.work_limit}))["status"]!=="valid_replay") throw Error("Missing reduced failure");
      const checkResult=(report: Report)=>fields(fields(report["check"])["result"]);
      const used=fields(checkResult(fields(run["report"]))["work"])["used"];
      for (const input of [{...broken,work_limit:String(Number(used)-1)},{...plan,analysis_work_limit:"0"}]) {
        const stopped=await invoke("check_reduced_safety",input);
        if (stopped["status"]!=="cutoff" || fields(stopped["report"])["trace"]!==null) throw Error("Wrong reduced cutoff");
      }

      const evidencePath="./tool-evidence.js";
      const {receiptResult}=fields(await import(evidencePath));
      if (typeof receiptResult !== "function") throw Error("Missing reduction receipt reader");
      const challenge=async (args: CheckReducedSafetyToolArguments,changes: Record<string, Mutation>)=>{
        const input=reductionRequest("check_reduced_safety",args);
        const baseline=fields(JSON.parse(session.execute(JSON.stringify(input))));
        const read=async (reply: unknown)=>{
          const raw=JSON.stringify(reply);
          return receiptResult({raw,presentation_sha256:await hash(raw)},input);
        };
        await read(baseline);
        for(const [fault,change] of Object.entries(changes)){
          const reply=structuredClone(baseline);
          const run=fields(reply["report"]);
          const report=fields(run["report"]);
          await change(run,report,checkResult(report));
          let rejected=false;
          try {await read(reply);} catch {rejected=true;}
          if(!rejected) throw Error("Accepted altered reduction: "+fault);
        }
      };
      await challenge(plan,{
        missing:(_,r)=>{delete r["binding_execution"];},
        impossible:(_,r)=>{fields(r["binding_execution"])["prefix_rejections"]="999";},
        classes:(_,r)=>{list(fields(list(fields(r["request"])["classes"])[0])["members"]).reverse();},
        strategy:(_,r)=>{delete fields(r["request"])["binding_strategy"];}
      });
      await challenge({...plan,analysis_work_limit:"0"},{
        exhausted:(_,r,result)=>{fields(result["work"])["used"]=fields(r["request"])["work_limit"];},
        unused:(_,r,result)=>{
          const work=fields(result["work"]);
          work["used"]=work["analysis"]="0";
        }
      });
      await challenge(broken,{
        trace:async (run,r)=>{
          const t=fields(JSON.parse(text(run["trace"])));
          list(fields(fields(t["payload"])["witness"])["steps"])[0]=null;
          t["sha256"]=await hash(JSON.stringify(t["payload"]));
          const trace=JSON.stringify(t);
          run["trace"]=trace;
          fields(r["trace"])["sha256"]=await hash(trace);
        },
        failed:(run,r)=>{run["trace"]=null;r["trace"]={status:"failed",diagnostic:{message:"missing"}};},
        budget:(_,r)=>{fields(r["request"])["work_limit"]="4999999";},
        identity:(_,r)=>{r["source_sha256"]="0".repeat(64);},
        scenario:(_,r)=>{fields(r["request"])["scenario"]="fifo";},
        work:(_,r,result)=>{
          const work=fields(result["work"]);
          work["replay"]=String(Number(work["used"])-Number(work["analysis"]));
        },
        judgement:(_,r,result)=>{result["judgement"]="met";},
        representatives:(_,r,result)=>{result["representatives"]="0";}
      });
      const ready=await invoke("inspect_reduction",plan);
      const readyReport=fields(ready["report"]);
      const decision=fields(readyReport["decision"]);
      if (ready["status"]!=="ready" || list(decision["required_state"]).join()!=="p" ||
          list(decision["omitted_state"]).join()!=="spare") throw Error("Wrong dependency closure");
      for (const [input,status] of [[{...plan,property:"NeverA"},"declined"],[order,"declined"],
        [{...plan,work_limit:text(readyReport["work"])},"ready"],[{...plan,work_limit:String(Number(readyReport["work"])-1)},"cutoff"],
        [{...plan,analysis_work_limit:"0"},"cutoff"]] satisfies [InspectReductionToolArguments,string][]) {
        if ((await invoke("inspect_reduction",input))["status"]!==status) throw Error("Wrong reduction decision");
      }
    } finally { session.free(); }
  },{source,delivery});
}

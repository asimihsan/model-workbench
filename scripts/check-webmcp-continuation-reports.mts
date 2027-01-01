import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckRequest} from "@workbench/check-request";
import type {ContinuationCheckToolArguments} from "@workbench/continuation-check-tool-arguments";
import type {ContinuationChoicesToolArguments} from "@workbench/continuation-choices-tool-arguments";
import type {ContinuationRequest} from "@workbench/continuation-request";
import type {FairnessRequest} from "@workbench/fairness-request";
import type {InspectFairnessToolArguments} from "@workbench/inspect-fairness-tool-arguments";
import type {InspectPropertyToolArguments} from "@workbench/inspect-property-tool-arguments";
import type {ObservationRequest} from "@workbench/observation-request";
import type {ReplayRequest} from "@workbench/replay-request";
import type {ReplayToolArguments} from "@workbench/replay-tool-arguments";
import type {VerifiedCheckToolArguments} from "@workbench/verified-check-tool-arguments";

type Call =
  | ["inspect_property", InspectPropertyToolArguments]
  | ["check_verified", VerifiedCheckToolArguments]
  | ["inspect_fairness", InspectFairnessToolArguments]
  | ["continuation_choices", ContinuationChoicesToolArguments]
  | ["continuation_check", ContinuationCheckToolArguments]
  | ["replay", ReplayToolArguments];

type WireRequest = CheckRequest | ContinuationRequest | FairnessRequest | ObservationRequest | ReplayRequest;
type ContinuationPoint = Omit<ContinuationChoicesToolArguments,"limit">;

interface BrowserEngine {
  default(): Promise<unknown>;
  WorkbenchSession: new () => {execute(request: string): string; free(): void};
}

export async function checkContinuationReports(page: Page, source: string, delivery: string) {
  await page.evaluate(async ({source,delivery}) => {
    const api = document.modelContext;
    if (!api) throw Error("Missing WebMCP browser API");
    const tools = await api.getTools();
    const enginePath = "./pkg/engine.js";
    const engine = await import(enginePath) as BrowserEngine;
    await engine.default();
    const session = new engine.WorkbenchSession();

    function fields(value: unknown): Record<string, unknown> {
      if (!value || typeof value !== "object" || Array.isArray(value)) throw Error("Expected a continuation report object");
      return value as Record<string, unknown>;
    }
    function text(value: unknown): string {
      if (typeof value !== "string") throw Error("Expected a continuation report string");
      return value;
    }
    function items(value: unknown): unknown[] {
      if (!Array.isArray(value)) throw Error("Missing continuation report rows");
      return value;
    }

    function directRequest(...[name,args]: Call): WireRequest {
      if (name === "check_verified") {
        const {work_limit,...query} = args;
        return {operation:name,...query,options:{work_limit}};
      }
      if (name === "continuation_choices") {
        const {limit,...point} = args;
        return {operation:"continuation",...point,command:{kind:"choices",limit}};
      }
      if (name === "continuation_check") {
        const {selected,...point} = args;
        return {operation:"continuation",...point,command:{kind:"check",selected:JSON.parse(selected)}};
      }
      if (name === "inspect_property") return {operation:name,...args};
      if (name === "inspect_fairness") return {operation:name,...args};
      return {operation:name,...args};
    }
    const invoke = async (...call: Call) => {
      const [name,args] = call;
      const tool = tools.find(t=>t.name==="model_workbench_"+name);
      if (!tool) throw Error("Missing "+name+" tool");
      const raw = await api.executeTool(tool,args);
      const answer = fields(typeof raw==="string"?JSON.parse(raw):raw);
      const direct = fields(JSON.parse(session.execute(JSON.stringify(directRequest(...call)))));
      if (direct["ok"] ? JSON.stringify(direct["report"])!==JSON.stringify(answer["report"]) :
          answer["status"]!=="diagnostic" || answer["kind"]!==fields(direct["error"])["kind"]) {
        throw Error(name+" diverged from direct WASM execution: "+answer["status"]);
      }
      const digest = await crypto.subtle.digest("SHA-256",new TextEncoder().encode(args.source));
      const hash = Array.from(new Uint8Array(digest),byte=>byte.toString(16).padStart(2,"0")).join("");
      if (answer["source_sha256"] !== hash) throw Error("Incorrect model identity");
      return answer;
    };
    const choices = (answer: Record<string, unknown>) => items(fields(answer["report"])["choices"]);
    const steps = (answer: Record<string, unknown>) => items(fields(fields(answer["report"])["witness"])["steps"]);
    const failure = (answer: Record<string, unknown>) => text(fields(answer["report"])["failure_trace"]);

    try {
      const args = {source,scenario:"fifo",property:"ConvergedWhenQuiescent",work_limit:"5000000"};
      const order = {source:delivery,scenario:"ScheduledRetry",property:"DeliveredAfterAcceptance",work_limit:"5000000"};
      const dependencies = await invoke("inspect_property",args);
      const impact = fields(fields(dependencies["report"])["influence"]);
      if (dependencies["status"] !== "inspected" || !items(impact["upstream_state"]).includes("pending") ||
          !items(impact["actions"]).map(fields).some(a=>a["name"] === "publish" &&
            items(a["writes"]).some(w=>fields(w)["target"] === "intent"))) {
        throw Error("Missing upstream deployment dependencies");
      }
      if ((await invoke("inspect_property",{...args,work_limit:"0"}))["status"] !== "cutoff" ||
          (await invoke("inspect_property",order))["status"] !== "unknown") throw Error("Overstated influence");
      const original = await invoke("check_verified",{...order,solver:"auto"});
      const checked = fields(original["report"]);
      const instance = text(checked["instance_artifact"]);
      const inspectedPin = await invoke("inspect_fairness",{...order,instance});
      if (inspectedPin["status"] !== "inspected") throw Error("Missing pinned assumptions");
      const branch = {...order,instance,trace:text(checked["trace"]),through:1} satisfies ContinuationPoint;
      const list = await invoke("continuation_choices",{...branch,limit:4});
      const alternatives = choices(list);
      if (list["status"] !== "complete" || alternatives.length !== 4) throw Error("Incomplete delivery alternatives "+JSON.stringify(list));
      if ((await invoke("continuation_choices",{...branch,limit:2}))["status"] !== "truncated" ||
          (await invoke("continuation_choices",{...branch,limit:4,work_limit:"0"}))["status"] !== "cutoff" ||
          (await invoke("continuation_choices",{...branch,limit:4,source:delivery+" "}))["status"] !== "diagnostic") {
        throw Error("Missing continuation boundary");
      }
      const first = {...branch,selected:JSON.stringify(alternatives[0])};
      if ((await invoke("continuation_check",{...first,work_limit:"0"}))["status"] !== "cutoff" ||
          (await invoke("continuation_check",{...first,instance:"{}"}))["status"] !== "diagnostic") throw Error("Unverified branch");
      const outcomes = [];
      for (const step of alternatives) {
        const choice = {...branch,selected:JSON.stringify(step)};
        const result = await invoke("continuation_check",choice);
        outcomes.push(result["status"]);
        if (result["status"] === "fair_failure") {
          const replay = await invoke("replay",{source:delivery,trace:failure(result),work_limit:order.work_limit});
          if (replay["status"] !== "valid_replay" || JSON.stringify(steps(replay)[1]) !== choice.selected) throw Error("Wrong delivery branch");
        }
      }
      if (outcomes.join() !== "discharged,no_fair_failure,fair_failure,fair_failure") throw Error("Unexpected delivery results "+outcomes);
      // Two real failures have the same selected stutter but different retained prefixes.
      const evidencePath = "./tool-evidence.js";
      const {continuationMatches} = fields(await import(evidencePath));
      if (typeof continuationMatches !== "function") throw Error("Missing continuation receipt reader");
      async function stutterAt(point: ContinuationPoint) {
        const options = await invoke("continuation_choices",{...point,limit:64});
        const stutter = choices(options).find(step => fields(step)["action"] === "@stutter");
        if (!stutter) throw Error("Missing stutter alternative");
        return JSON.stringify(stutter);
      }
      async function extend(through: number) {
        const initial = await invoke("continuation_check",{...branch,through,selected:await stutterAt({...branch,through})});
        const point = {...branch,trace:failure(initial),through:3};
        const next = await invoke("continuation_check",{...point,selected:await stutterAt(point)});
        if (next["status"] !== "fair_failure") throw Error("Expected a repeatable failed branch");
        const replayed = await invoke("replay",{source:delivery,trace:failure(next),work_limit:order.work_limit});
        if (replayed["status"] !== "valid_replay") throw Error("Branch replay failed");
        return {point,next,steps:steps(replayed)};
      }
      const left = await extend(1), right = await extend(2);
      if (JSON.stringify(left.steps[3]) !== JSON.stringify(right.steps[3]) ||
          JSON.stringify(left.steps.slice(0,3)) === JSON.stringify(right.steps.slice(0,3))) {
        throw Error("Need different histories and the same step");
      }
      const report = fields(left.next["report"]);
      const swapped = {...report,failure_trace:failure(right.next)};
      if (continuationMatches({...left.point,command:{kind:"check",selected:report["selected"]}},
          swapped,report["trace_sha256"],left.next["source_sha256"])) throw Error("Accepted a different failure prefix");
    } finally { session.free(); }
  },{source,delivery});
}

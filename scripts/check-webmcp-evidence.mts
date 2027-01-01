import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckRequest} from "@workbench/check-request";
import type {ContrastRequest} from "@workbench/contrast-request";
import type {DescribeRequest} from "@workbench/describe-request";
import type {ContrastToolArguments} from "@workbench/contrast-tool-arguments";
import type {DescribeToolArguments} from "@workbench/describe-tool-arguments";
import type {InvariantCoverageToolArguments} from "@workbench/invariant-coverage-tool-arguments";
import type {OrdinaryCheckToolArguments} from "@workbench/ordinary-check-tool-arguments";
import type {ReplayDiagramToolArguments} from "@workbench/replay-diagram-tool-arguments";
import type {ReplayToolArguments} from "@workbench/replay-tool-arguments";
import type {ShortenLoopToolArguments} from "@workbench/shorten-loop-tool-arguments";
import type {VerifiedCheckToolArguments} from "@workbench/verified-check-tool-arguments";

type ToolArguments = {
  check: OrdinaryCheckToolArguments;
  check_verified: VerifiedCheckToolArguments;
  contrast: ContrastToolArguments;
  describe: DescribeToolArguments;
  invariant_coverage: InvariantCoverageToolArguments;
  replay: ReplayToolArguments;
  replay_diagram: ReplayDiagramToolArguments;
  shorten_loop: ShortenLoopToolArguments;
};
type ToolCall = {[Name in keyof ToolArguments]: [Name, ToolArguments[Name]]}[keyof ToolArguments];

interface Session {
  execute(request: string): string;
  matches_action_locations(source: string, locations: string): boolean;
}
interface BrowserEngine {
  default(): Promise<unknown>;
  WorkbenchSession: new () => Session;
}

// These fixtures inspect and deliberately corrupt raw replies. The admission
// types above constrain the requests without relying on the production decoder.
interface SmokeReply {
  status: string;
  kind?: string;
  source_sha256: string;
  report: any;
  locations?: SourceInventory;
  variables?: unknown;
}
type Mutation = (report: SmokeReply["report"]) => void;

interface ReceiptChecks {
  contrastMatches(request: ContrastToolArguments, report: unknown, hash: string, session?: Session): boolean;
}

interface GuardEdge {
  source: number;
  rule: number;
  evidence: {status: string};
}
interface FairnessRule {
  action: string;
  strength: string;
  enabled_count: number;
  satisfied_count: number;
  positions: string[];
}
interface ByteSpan {
  start: number;
  end: number;
}
interface SourceDeclaration {
  name: ByteSpan;
  target: {
    kind: string;
    guard: ByteSpan;
    assignments: {variable: ByteSpan; expression: ByteSpan}[];
  };
}
interface SourceInventory {
  schema: string;
  source_sha256: string;
  declarations_sha256: string;
  declarations: SourceDeclaration[];
}

interface Inputs {
  source: string;
  changed: string;
  fair: string;
  publishing: string;
  garden: string;
}

export function runWebMcpEvidence(page: Page, inputs: Inputs) {
  return page.evaluate(async ({source,changed,fair,publishing,garden}) => {
    const api = document.modelContext;
    if (!api) throw Error("Missing WebMCP browser API");
    const tools = await api.getTools();
    const enginePath = "./pkg/engine.js";
    const engine = await import(enginePath) as BrowserEngine;
    await engine.default();
    const session = new engine.WorkbenchSession();
    const hex = (bytes: ArrayBuffer) => Array.from(new Uint8Array(bytes), byte => byte.toString(16).padStart(2, "0")).join("");
    const invoke = async (...[name, args]: ToolCall): Promise<SmokeReply> => {
      const tool = tools.find(t => t.name === "model_workbench_"+name);
      if (!tool) throw Error("Missing WebMCP tool " + name);
      const result = await api.executeTool(tool,args);
      const answer = (typeof result === "string" ? JSON.parse(result) : result) as SmokeReply;
      if (name !== "describe" && name !== "check") {
        let request;
        if (name === "check_verified") {
          const {work_limit,...query} = args;
          request = {operation:name,...query,options:{work_limit}} satisfies CheckRequest;
        } else {
          request = {operation:name,...args};
        }
        const direct = JSON.parse(session.execute(JSON.stringify(request)));
        if (direct.ok ? JSON.stringify(direct.report) !== JSON.stringify(answer.report)
                      : answer.status !== "diagnostic" || answer.kind !== direct.error.kind) {
          throw Error(name+" diverged from direct WASM execution: "+answer.status);
        }
        const digest = await crypto.subtle.digest("SHA-256",new TextEncoder().encode(args.source));
        if (answer.source_sha256 !== hex(digest)) throw Error("Incorrect model identity");
      }
      return answer;
    };
    // Reuse only checked text in a new request. Keep artifact bytes as received.
    function reportField(report: unknown, path: string[]): unknown {
      let value = report;
      for (const key of path) {
        if (!value || typeof value !== "object" || !Object.hasOwn(value, key)) {
          throw Error("Missing report field " + path.join("."));
        }
        value = (value as Record<string, unknown>)[key];
      }
      return value;
    }

    function reportText(report: unknown, ...path: string[]): string {
      const value = reportField(report, path);
      if (typeof value !== "string" || value.length === 0) {
        throw Error("Expected report text at " + path.join("."));
      }
      return value;
    }

    const args = {source,scenario:"fifo",property:"ConvergedWhenQuiescent",work_limit:"5000000"};
    const predicate = "Y".repeat(177);
    const generated = "model Demo { predicate "+predicate+" = true " +
      Array.from({length:270},(_,i)=>"scenario S"+i+" {} find instance "+predicate+" in S"+i).join(" ")+" }";
    const pair = {source,mode:"behavior",baseline:"reorderable",alternative:"fifo",property:args.property,work_limit:args.work_limit} satisfies ContrastToolArguments;
    const blockedArgs = {...args,source:source.replace("when queueCanTake(", "when false and queueCanTake(")};
    const blockedCoverage = await invoke("invariant_coverage",blockedArgs);
    const repaired = await invoke("contrast",pair);
    const trace = reportText(repaired.report,"baseline","replay","trace");
    const replay = {source,trace,work_limit:args.work_limit} satisfies ReplayToolArguments;
    const expanded = await invoke("replay_diagram",{...replay,detail:"full"});
    if (!expanded.report.mermaid.includes("order=Reorderable") ||
        !expanded.report.mermaid.includes("initial<br/>published=")) throw Error("Missing starting assumptions");
    const envelope = JSON.parse(trace);
    const positional = JSON.stringify([envelope.version,envelope.sha256,Object.values(envelope.payload)]);
    const fairPair = {...pair,source:fair,mode:"fairness",baseline:"Weak",alternative:"Strong",property:"NoStarvation"} satisfies ContrastToolArguments;
    const fairness = await invoke("contrast",fairPair);
    const fairTrace = reportText(fairness.report,"baseline","replay","trace");
    const fairReplay = await invoke("replay",{...replay,source:fair,trace:fairTrace,explain_fairness:true});
    const diagnose = (guard_work_limit: string) => invoke("replay",{...replay,source:fair,
      trace:fairTrace,explain_fairness:true,guard_work_limit});
    const guardCutoff = await diagnose("0");
    const full = await diagnose("100000");
    if (guardCutoff.status !== "valid_replay" || !guardCutoff.report.guards.exhausted ||
        guardCutoff.report.guards.edges[0].evidence.status !== "cutoff" ||
        full.report.guards.exhausted || full.report.work !== fairReplay.report.work ||
        Object.hasOwn(fairReplay.report,"guards")) throw Error("Guard work changed replay");
    const originalLoop = JSON.parse(fairTrace);
    const loopSteps = originalLoop.payload.witness.steps;
    const one = 4;
    if (originalLoop.payload.lasso.loop_start !== 1 || loopSteps.length!==7 ||
        JSON.stringify(loopSteps.slice(1,4))!==JSON.stringify(loopSteps.slice(4))) throw Error("Fair Lock fixture changed");
    loopSteps.push(...loopSteps.slice(originalLoop.payload.lasso.loop_start));
    originalLoop.sha256 = hex(await crypto.subtle.digest("SHA-256",
      new TextEncoder().encode(JSON.stringify(originalLoop.payload))));
    const doubled = {...replay,source:fair,trace:JSON.stringify(originalLoop)};
    const shorter = await invoke("shorten_loop",doubled);
    if (shorter.status !== "shortened" || shorter.report.outcome.retained_steps!==one ||
        shorter.report.outcome.original_steps!==loopSteps.length) throw Error("Wrong shortened loop");
    const again = {...doubled,trace:reportText(shorter.report,"outcome","trace")};
    const kept = JSON.parse(again.trace).payload;
    if (JSON.stringify(kept.lasso)!==JSON.stringify(originalLoop.payload.lasso) ||
        JSON.stringify(kept.witness.steps)!==JSON.stringify(loopSteps.slice(0,one))) throw Error("Changed retained prefix");
    if ((await invoke("replay",again)).status!=="valid_replay" ||
        (await invoke("shorten_loop",again)).status!=="unchanged" ||
        (await invoke("shorten_loop",{...doubled,work_limit:"0"})).status!=="cutoff" ||
        (await invoke("shorten_loop",replay)).status!=="diagnostic") throw Error("Incorrect loop evidence");
    const rules = fairReplay.report.fairness.rules;
    const edges = fairReplay.report.disabling_edges;
    const waiting = rules.findIndex((r: {action: string; satisfied_count: number})=>r.action==="acquire" && r.satisfied_count===0);
    const lost = full.report.guards.edges.filter((edge: GuardEdge) => edge.rule===waiting) as GuardEdge[];
    if (lost.length!==2 || lost.some(({source,evidence},i)=>source!==[2,5][i] ||
        evidence.status!=="relation_without_changing_successor")) throw Error("Incorrect acquisition diagnosis");
    if (edges.kind!=="replay_disabling_v1" || edges.rules.length!==4 ||
        edges.rules[waiting].count!==2 || JSON.stringify(edges.rules[waiting].sources)!=="[2,5]") {
      throw Error("Missing Fair Lock disabling transitions");
    }
    if (rules.length !== 4 || !rules.some((rule: FairnessRule)=>rule.action==="acquire" && rule.strength==="weak" &&
        rule.enabled_count>0 && rule.satisfied_count===0 && rule.positions.includes("disabled"))) throw Error("Missing intermittent acquisition");
    if ((await invoke("replay",{...replay,explain_fairness:true})).report.fairness!==null) throw Error("Finite fairness claim");
    const supplied = {...pair,baseline_trace:positional,state:0};
    const inspection = await invoke("contrast",supplied);
    if (inspection.report.baseline.origin !== "supplied" || inspection.report.baseline.result !== null ||
        inspection.report.baseline.replay.trace !== positional || inspection.report.selected_state.incoming_call !== null ||
        inspection.report.selected_state.alternative_reached !== true ||
        inspection.report.alternative.result.outcome !== "holds") throw Error("Wrong supplied comparison");
    const hail = {...pair,source:garden,baseline:"HailWithShed",alternative:"NoShed",
      property:"BedIsWatered",work_limit:"100000"};
    const interrupted = await invoke("contrast",hail);
    if (interrupted.report.assessment.path.blocked_step.action !== "hailFalls") throw Error("Missing storm");
    const blockedCall = reportField(repaired.report, ["assessment","path","blocked_step","call"]);
    if (typeof blockedCall !== "number" || !Number.isInteger(blockedCall) ||
        blockedCall < 1 || blockedCall > 0xffff_ffff) {
      throw Error("Expected a positive u32 blocked call index");
    }
    for (const state of [blockedCall-1,blockedCall]) {
      const step = await invoke("contrast",{...supplied,baseline_trace:trace,state});
      if (step.report.selected_state.alternative_reached !== (state < blockedCall)) throw Error("Rollback guide lost the blocked call");
    }
    const stopped = await invoke("contrast",{...supplied,work_limit:"0"});
    if (stopped.status !== "cutoff" || stopped.report.baseline.replay !== null ||
        stopped.report.selected_state.alternative_reached !== null) throw Error("Replay cutoff treated as verified");
    const schedule = {...pair,source:changed,baseline:"A",alternative:"B",property:"Safe"};
    const discovery = await invoke("contrast",schedule);
    const path = {...schedule,baseline_trace:reportText(discovery.report,"baseline","replay","trace")};
    const compared: SmokeReply[] = [];
    for (const state of [0,1,2,3,4]) {
      const current = await invoke("contrast",{...path,state});
      const position = current.report.selected_state;
      if (position.state !== state || position.alternative_reached !== [true,true,true,false,null][state] ||
          current.report.alternative.result.outcome !== "violation") throw Error("Wrong alternative state "+state);
      if (state === 1 && (position.incoming_call.action !== "one" || position.difference.changes[0].name !== "bad")) throw Error("Lost policy change");
      compared.push(current);
    }
    const evidencePath = "./tool-evidence.js";
    const {contrastMatches: accepts} = await import(evidencePath) as ReceiptChecks;
    // Exercise every whole-work cutoff around replay, assessment and independent search.
    const located = ("// 📬 action deliver\n"+source).replace(/\r?\n/g,"\r\n");
    const compact = await invoke("describe",{source:located});
    const disabled = await invoke("describe",{source:located,include_action_locations:false});
    if ("locations" in compact || JSON.stringify(compact)!==JSON.stringify(disabled)) throw Error("Compact describe changed");
    const discoveryArgs = {source:located,include_action_locations:true};
    const discoveryReply = await invoke("describe",discoveryArgs);
    const directLocations = JSON.parse(session.execute(JSON.stringify({
      operation:"describe",include_variables:true,...discoveryArgs,
    } satisfies DescribeRequest))).report.locations;
    const {locations,...summaryFields} = discoveryReply;
    const originalHash = hex(await crypto.subtle.digest("SHA-256",new TextEncoder().encode(located)));
    if (summaryFields.status!=="declared" || summaryFields.source_sha256!==originalHash ||
        JSON.stringify(summaryFields)!==JSON.stringify(compact)) throw Error("Changed discovery fields");
    if (!locations) throw Error("Missing action location inventory");
    const matches = (rows: unknown) => session.matches_action_locations(located,JSON.stringify(rows));
    const altered = structuredClone(locations);
    altered.declarations.find(d=>d.target.kind==="action")!.target.assignments[0]!.expression.start++;
    const positionalLocation = structuredClone(locations);
    const action = positionalLocation.declarations.find(d=>d.target.kind==="action")!;
    Object.assign(action, {name: [action.name.start,action.name.end]});
    if (!matches(locations) || matches(positionalLocation) || matches(altered) || matches({...locations,declarations:[]}) ||
        matches({...locations,declarations_sha256:[locations.declarations_sha256]})) throw Error("Unverified action inventory");
    if (locations?.schema!=="model-workbench/editor-locations/v2" ||
        locations.source_sha256!==compact.source_sha256 ||
        JSON.stringify(locations)!==JSON.stringify(directLocations)) throw Error("Location identity mismatch");
    const raw = new TextEncoder().encode(located);
    const slice = (span: ByteSpan) => new TextDecoder("utf-8",{fatal:true}).decode(raw.slice(span.start,span.end));
    const call = locations.declarations.find(row=>row.target.kind==="action" && slice(row.name)==="deliver");
    if (!call || slice(call.target.guard)!=="queueCanTake(pending, id, order == Fifo)" ||
        slice(call.target.assignments[1]!.variable)!=="running" ||
        slice(call.target.assignments[1]!.expression)!=="put(running, payload(id).to, payload(id).release)") {
      throw Error("Lost Rollback source locations");
    }
    const many = "model Many { var x: Bool init { x } "+
      Array.from({length:360},(_,i)=>"action tick"+i+"() when x { x := x }").join("\n")+" }";
    const limited = await invoke("describe",{source:many,include_action_locations:true});
    if (limited.status!=="output_limit" || "locations" in limited ||
        (await invoke("describe",{source:many})).status!=="declared") throw Error("Partial or unbounded locations");
    const variables = (await invoke("describe",{source:changed})).variables;
    if (JSON.stringify(variables) !== '["phase","bad"]') throw Error("Variable discovery order");
    const observed = {...path,observables:["bad","phase"]} satisfies ContrastToolArguments;
    const watched = await invoke("contrast",observed);
    const summary = watched.report.assessment.observations;
    if (summary.compared_states !== 3 || summary.scheduled_states !== 4 ||
        summary.variables[0].first_different_state !== 1 || summary.variables[0].last_state_differs !== false ||
        summary.variables[1].differing_states !== 0) throw Error("Wrong aligned prefix");
    for (const mutate of ([
      r=>r.assessment.path.blocked_step.source_state=0,
      r=>r.observables.reverse(),r=>r.assessment.observations.variables.reverse(),
      r=>r.assessment.observations.variables[1].last_state_differs=true,
      r=>r.assessment.observations.compared_states=4,r=>delete r.assessment.observations
    ] satisfies Mutation[])) {
      const invalid = structuredClone(watched.report);
      mutate(invalid);
      if (accepts(observed,invalid,discovery.source_sha256,session)) throw Error("Contradictory observations");
    }
    for (const query of [schedule,path,observed,{...schedule,observables:observed.observables}]) {
      const input = {...query,operation:"contrast",state:1} satisfies ContrastRequest;
      const complete = JSON.parse(session.execute(JSON.stringify(input))).report;
      const bound = Number(complete.work);
      if (complete.status !== "complete" || !Number.isSafeInteger(bound) || bound < 1 || bound > 2000) throw Error("Unbounded comparison control");
      let unassessed = false;
      for (let i=0; i<=bound+1; i++) {
        input.work_limit = String(i);
        const result = JSON.parse(session.execute(JSON.stringify(input))).report;
        if (result.status !== (i<bound ? "cutoff" : "complete") ||
            !accepts(input,result,discovery.source_sha256,session)) throw Error("Comparison budget "+i);
        if (result.baseline.replay && !result.assessment.path) {
          unassessed = true;
          for (const claim of [true,false]) {
            result.selected_state.alternative_reached = claim;
            if (accepts(input,result,discovery.source_sha256,session)) throw Error("Claim before assessment at "+i);
          }
        }
        if (result.assessment.path?.status === "unfinished") {
          for (const claim of result.assessment.path.completed_steps < 1 ? [true,false] : [false]) {
            result.selected_state.alternative_reached = claim;
            if (accepts(input,result,discovery.source_sha256,session)) throw Error("Unfounded partial claim at "+i);
          }
        }
      }
      if (!unassessed) throw Error("Missing replay boundary");
    }
    function reject(input: ContrastToolArguments, result: SmokeReply, mutate: Mutation) {
      const report = structuredClone(result.report);
      mutate(report);
      if (accepts(input,report,result.source_sha256)) throw Error("Accepted altered comparison "+mutate);
    }
    for (const change of ([
      r=>r.selected_state.baseline=compared[2]!.report.selected_state.baseline,
      r=>r.selected_state.incoming_call=compared[2]!.report.selected_state.incoming_call,
      r=>r.selected_state.difference.state=2, r=>r.selected_state.difference=null,
      r=>r.alternative.replay=r.baseline.replay, r=>r.baseline.replay.calls=0, r=>r.baseline.replay.trace+=" ",
      r=>r.baseline.origin="search", r=>r.baseline.result=discovery.report.baseline.result,
      r=>r.selected_state.state=2, r=>r.selected_state.alternative_reached=null
    ] satisfies Mutation[])) reject({...path,state:1},compared[1]!,change);
    for (const first of [null,2]) {
      reject({...path,state:1},compared[1]!,r=>r.assessment.path.first_different_state=first);
    }
    reject({...path,state:3},compared[3]!,r=>r.selected_state.alternative_reached=true);
    const pin = await invoke("check_verified",{source:fair,scenario:"Weak",property:"NoStarvation",solver:"auto",work_limit:args.work_limit});
    const fairSelection = {...fairPair,instance:reportText(pin.report,"instance_artifact"),
      baseline_trace:reportText(pin.report,"trace"),state:0} satisfies ContrastToolArguments;
    const common = await invoke("contrast",fairSelection);
    reject(fairSelection,common,r=>r.instance=null);
    reject(fairSelection,common,r=>r.instance.scope={});
    if (common.report.assessment.disposition !== "excluded_by_fairness" ||
        common.report.baseline.origin !== "supplied" || common.report.alternative.result.outcome !== "holds") throw Error("Invalid fairness comparison");
    for (const invalid of [{...supplied,instance:fairSelection.instance},{...fairSelection,instance:"{}"},
        {...supplied,source:source+" "},{...supplied,baseline:"fifo",alternative:"reorderable"}]) {
      if ((await invoke("contrast",invalid)).status !== "diagnostic") throw Error("Invalid comparison evidence accepted");
    }
    // The same scenarios have opposite answers under two valid configurations.
    const policy = {source:`model Delivery {
      const enabled: Bool
      var done: Bool
      init { not done }
      action deliver() when enabled and not done { done := true }
      temporal Progress = always(not done implies eventually(done))
      scenario Free {}
      scenario Weak extends Free { assume weak_fair(deliver()) }
      scenario On extends Free { bind enabled = true }
      scenario Off extends Free { bind enabled = false }
      check Progress in Free
      check Progress in Weak
      check Progress in On
      check Progress in Off
    }`,property:"Progress",work_limit:args.work_limit};
    const variants: {query: ContrastToolArguments; result: SmokeReply}[] = [];
    for (const scenario of ["On","Off"]) {
      const found = await invoke("check_verified",{...policy,scenario,solver:"auto"});
      const query = {...policy,mode:"fairness",baseline:"Free",alternative:"Weak",instance:reportText(found.report,"instance_artifact")} satisfies ContrastToolArguments;
      const result = await invoke("contrast",query);
      if (result.report.alternative.result.outcome !== (scenario === "On" ? "holds" : "violation")) throw Error("Wrong pinned progress");
      variants.push({query,result});
    }
    for (const [a,b] of [[0,1],[1,0]] as const) {
      const {query,result} = variants[a]!;
      reject(query,result,r=>r.alternative=variants[b]!.result.report.alternative);
      reject(query,result,r=>{
        const {result,replay} = variants[b]!.result.report.alternative;
        Object.assign(r.alternative,{result,replay});
      });
      reject(variants[b]!.query,result,r=>r.instance=variants[b]!.result.report.instance);
    }
    const structural = {source:publishing,scenario:"S",property:"Valid",solver:"auto",work_limit:args.work_limit} satisfies VerifiedCheckToolArguments;
    const verified = await invoke("check_verified",structural);
    const pinned = {...structural,instance:reportText(verified.report,"instance_artifact")};
    const behavior = await invoke("check_verified",{...args,scenario:"reorderable",solver:"exhaustive"});
    return [
      await invoke("describe",{source}),
      await invoke("check",args),
      await invoke("check",{...args,scenario:"reorderable"}),
      await invoke("check",{...args,work_limit:"0"}),
      await invoke("check",{...args,scenario:"Missing"}),
      await invoke("describe",{source:generated}),
      await invoke("describe",{source:generated.replaceAll(predicate,"Y".repeat(260))}),
      await invoke("describe",{source:"model Demo { sig C predicate P = true scenario S { scope C = exactly 4097 } find instance P in S }"}),
      interrupted,repaired,
      await invoke("replay",replay),
      await invoke("replay",{...replay,source:source+" "}),
      await invoke("contrast",{...pair,work_limit:"0"}),
      await invoke("contrast",{...pair,baseline:"fifo",alternative:"reorderable"}),
      discovery,
      fairness,
      await invoke("replay",{...replay,work_limit:"0"}),
      await invoke("contrast",{...pair,work_limit:String(BigInt(reportText(repaired.report,"work"))-1n)}),
      await invoke("contrast",{...pair,mode:"fairness"}),
      await invoke("contrast",{...fairPair,mode:"behavior"}),
      await invoke("replay",{...replay,trace:" "+trace+" "}),
      await invoke("replay_diagram",replay),
      await invoke("replay_diagram",{...replay,source:fair,trace:fairTrace}),
      await invoke("replay_diagram",{...replay,trace:positional}),
      await invoke("replay_diagram",{...replay,source:source+" "}),
      await invoke("replay_diagram",{...replay,work_limit:"0"}),
      await invoke("replay",{...replay,trace:positional}),
      await invoke("replay",{...replay,source:fair,trace:fairTrace}),
      await invoke("replay",{...replay,trace:JSON.stringify(Object.values(envelope))}),
      await invoke("replay",{...replay,trace:JSON.stringify({...envelope,payload:Object.values(envelope.payload)})}),
      await invoke("invariant_coverage",args),
      blockedCoverage,
      await invoke("invariant_coverage",{...blockedArgs,work_limit:String(BigInt(reportText(blockedCoverage.report,"work"))-1n)}),
      await invoke("invariant_coverage",{...args,scenario:"reorderable"}),
      await invoke("invariant_coverage",{...args,property:"Quiescent"}),
      await invoke("invariant_coverage",{
        ...args, scenario:"S", property:"Safe",
        source:`model Branches {
          enum Marker { Tag }
          enum Container { Wrapped(Bool) }
          init { true }
          invariant Safe = Wrapped((match Tag { Tag => true })) == Wrapped(true)
          scenario S {}
          check Safe in S
        }`
      }),
      verified,
      await invoke("check_verified",pinned),
      await invoke("check_verified",{...pinned,solver:"owned"}),
      await invoke("check_verified",{...pinned,source:publishing+" "}),
      await invoke("check_verified",{...structural,source:publishing.replace("scenario S","fact Impossible = false\n scenario S")}),
      await invoke("check_verified",{...structural,solver:"owned",work_limit:"0"}),
      behavior,
      await invoke("replay",{...replay,trace:reportText(behavior.report,"trace")})
    ];
  },inputs);
}

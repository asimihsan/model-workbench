import type {Page, Route} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckRequest} from "@workbench/check-request";
import type {OrdinaryCheckToolArguments} from "@workbench/ordinary-check-tool-arguments";
import type {ReplayToolArguments} from "@workbench/replay-tool-arguments";
import type {VerifiedCheckToolArguments} from "@workbench/verified-check-tool-arguments";

type WireCheck = Extract<CheckRequest, {operation: "check"}>;
type CheckOptions = NonNullable<WireCheck["options"]>;
type CanonicalKeys = NonNullable<OrdinaryCheckToolArguments["canonical_keys"]>;

interface Session {
  execute(request: string): string;
  presentation_sha256(): string;
  free(): void;
}

interface BrowserEngine {
  default(): Promise<unknown>;
  WorkbenchSession: new () => Session;
}

// Exercise the shipped registration and compare every policy to direct WASM.
export async function checkPolicy(page: Page, source: string, packages: string, fair: string) {
  await page.evaluate(async ({source,packages,fair}) => {
    const api = document.modelContext;
    if (!api) throw Error("Missing WebMCP browser API");
    const tool = (await api.getTools()).find(tool => tool.name === "model_workbench_check");
    if (!tool) throw Error("Missing ordinary check tool");
    const enginePath = "./pkg/engine.js";
    const engine = await import(enginePath) as BrowserEngine;
    await engine.default();
    const session = new engine.WorkbenchSession();
    function fields(value: unknown): Record<string, unknown> {
      if (!value || typeof value !== "object" || Array.isArray(value)) throw Error("Expected an ordinary check object");
      return value as Record<string, unknown>;
    }
    function text(value: unknown): string {
      if (typeof value !== "string") throw Error("Expected an ordinary check artifact");
      return value;
    }
    const invoke = async (args: OrdinaryCheckToolArguments) => {
      const result = await api.executeTool(tool,args);
      return fields(typeof result === "string" ? JSON.parse(result) : result);
    };
    const args = {source,scenario:"fifo",property:"ConvergedWhenQuiescent",work_limit:"5000000"} satisfies OrdinaryCheckToolArguments;
    try {
      // Keep the ordinary search policy while carrying its exact witness to replay.
      const replay = (await api.getTools()).find(t => t.name === "model_workbench_replay");
      if (!replay) throw Error("Missing replay tool");
      const traces: [OrdinaryCheckToolArguments,string][] = [
        [args,"holds"],
        [{...args,work_limit:"0"},"cutoff"],
        [{...args,scenario:"reorderable",execution:"enumerate"},"violation"],
        [{...args,property:"Quiescent"},"found"],
        [{...args,source:fair,scenario:"Weak",property:"NoStarvation"},"violation"]
      ];
      for (const [query,expected] of traces) {
        const {source,scenario,property,work_limit,execution="auto"} = query;
        const answer = await invoke({...query,include_trace:true});
        if (typeof work_limit !== "string") throw Error("Missing ordinary work limit");
        const request = {operation:"check",source,scenario,property,options:{work_limit,execution}} satisfies WireCheck;
        const raw = JSON.parse(session.execute(JSON.stringify(request)));
        if (answer["outcome"] !== expected || !raw.ok || answer["trace"] !== raw.report.trace ||
            fields(answer["stats"])["work"] !== raw.report.stats.work) throw Error("Ordinary trace or accounting changed");
        if (expected === "violation" || expected === "found") {
          const input = {source,trace:text(answer["trace"]),work_limit} satisfies ReplayToolArguments;
          const reply = await api.executeTool(replay,input);
          const result = fields(typeof reply === "string" ? JSON.parse(reply) : reply);
          const selection = fields(fields(result["report"])["selection"]);
          if (result["status"] !== "valid_replay" || selection["property"] !== property ||
              selection["scenario"] !== scenario) throw Error("Ordinary trace did not replay");
        } else if (answer["trace"] !== null) throw Error("Unexpected execution");
      }
      if (Object.hasOwn(await invoke({...args,scenario:"reorderable"}),"trace") ||
          Object.hasOwn(await invoke({...args,include_trace:false}),"trace")) throw Error("Summary changed");
      // A genuine trace from a different successful query must not be
      // accepted under the original selection at the final Worker boundary.
      const evidencePath = "./tool-evidence.js";
      const {receiptResult,generationMatches} = fields(await import(evidencePath));
      if (typeof receiptResult !== "function" || typeof generationMatches !== "function") throw Error("Missing ordinary receipt readers");
      const digest = async (text: string) => Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",
        new TextEncoder().encode(text))),b=>b.toString(16).padStart(2,"0")).join("");
      const req={operation:"check",source,property:args.property,scenario:"reorderable",include_trace:true,
        options:{work_limit:args.work_limit,generation:"auto",execution:"auto"}} satisfies WireCheck;
      const raw=session.execute(JSON.stringify(req));
      const presentation_sha256=session.presentation_sha256();
      const original=await receiptResult({raw,presentation_sha256},req);
      if (fields(original)["outcome"]!=="violation") throw Error("Missing ordinary receipt");
      const other=JSON.parse(session.execute(JSON.stringify({...req,scenario:"fifo",property:"Quiescent"})));
      const editReports: ((report: Record<string, unknown>) => void)[] = [
        r=>{r["trace"]=other.report.trace;},
        r=>{r["trace"]=null;},
        r=>{fields(r["selection"])["bindings"]=other.report.selection.bindings;},
        r=>{r["work_limit"]="1";}
      ];
      for (const edit of editReports) {
        const copy=JSON.parse(raw);
        edit(copy.report);
        for (const hash of [presentation_sha256,await digest(JSON.stringify(copy))]) {
          let refused=false;
          try {await receiptResult({raw:JSON.stringify(copy),presentation_sha256:hash},req);}
          catch {refused=true;}
          if (!refused) throw Error("Accepted exchanged ordinary evidence");
        }
      }
      // Both witnesses replay against this query, but the second is from
      // a different free choice. Only the original is evidence for this run.
      const free={...req,scenario:"S",property:"Bad",source:`model Test {
        const choice: Bool var x: Bool init { x == choice }
        invariant Bad = x action advance() when x { x := false }
        predicate Pick = choice scenario S {} check Bad in S find instance Pick in S }`};
      const first=JSON.parse(session.execute(JSON.stringify(free)));
      const pick=JSON.parse(session.execute(JSON.stringify({...free,include_trace:false,property:"Pick"})));
      const pinned=JSON.parse(session.execute(JSON.stringify({operation:"check_pinned",source:free.source,
        property:"Bad",scenario:"S",instance:pick.report.instance_artifact,options:free.options})));
      if (first.report.stats.named_edges!=="0" || JSON.parse(pinned.report.trace).payload.witness.steps.length!==1)
        throw Error("Missing free choice control");
      // A genuine configuration from the same scenario still cannot be
      // substituted for the free choice recorded by this execution.
      const both={...free,include_instance:true};
      const combined=JSON.parse(session.execute(JSON.stringify(both)));
      const returned=await invoke({source:free.source,scenario:"S",property:"Bad",
        work_limit:args.work_limit,include_instance:true,include_trace:true});
      if (!combined.ok || returned["instance_artifact"]!==combined.report.instance_artifact ||
          returned["trace"]!==first.report.trace || returned["instance_artifact"]===pick.report.instance_artifact)
        throw Error("Missing original configuration or trace");
      combined.report.instance_artifact=pick.report.instance_artifact;
      combined.report.instance_sha256=await digest(combined.report.instance_artifact);
      const substituted=JSON.stringify(combined);
      if (await receiptResult({raw:substituted,presentation_sha256:await digest(substituted)},both)
          .then(()=>true,()=>false)) throw Error("Accepted a configuration from another execution");
      const selection={source:free.source,scenario:"S",property:"Pick",work_limit:args.work_limit};
      const saved=await invoke({...selection,include_instance:true});
      if (saved["outcome"]!=="instance_found" || saved["instance_artifact"]!==pick.report.instance_artifact ||
          Object.hasOwn(saved,"trace") || Object.hasOwn(await invoke(selection),"instance_artifact") ||
          (await invoke({...selection,include_instance:true,work_limit:"0"}))["instance_artifact"]!==null)
        throw Error("Structural configuration export changed the summary");
      const only={...free,property:"Pick",include_trace:false,include_instance:true};
      const selected=session.execute(JSON.stringify(only));
      // Recompute all transport digests to exercise structural rejection.
      function bindings(instance: Record<string, unknown>): unknown[] {
        const value = instance["bindings"];
        if (!Array.isArray(value)) throw Error("Missing fixture bindings");
        return value;
      }
      const editInstances: ((instance: Record<string, unknown>) => void)[] = [
        i=>bindings(i).push(bindings(i)[0]), i=>bindings(i)[0]=null,
        i=>fields(bindings(i)[0])["value"]={kind:"bool",value:"false"},
        i=>fields(bindings(i)[0])["value"]={kind:"map",value:[[null]]},
        i=>fields(bindings(i)[0])["value"]={kind:"atom",value:{sort:"Absent",name:"X"}},
        i=>i["extra"]=true, i=>i["scope"]={Another:["X"]}
      ];
      for (const edit of editInstances) {
        const copy=JSON.parse(selected);
        const artifact=JSON.parse(copy.report.instance_artifact);
        edit(fields(artifact.payload.instance));
        artifact.sha256=await digest(JSON.stringify(artifact.payload));
        copy.report.instance_artifact=JSON.stringify(artifact);
        copy.report.instance_sha256=await digest(copy.report.instance_artifact);
        const malformed=JSON.stringify(copy);
        if (await receiptResult({raw:malformed,presentation_sha256:await digest(malformed)},only)
            .then(()=>true,()=>false)) throw Error("Malformed instance passed ordinary receipt validation");
      }
      for (const [type,condition] of [["TotalMap<Key,Bool>","true"],["Set<Key>","A in mapping and B in mapping"]]) {
        const request={...only,source:`model Test { enum Key { A, B } const mapping: ${type}
          predicate Pick = ${condition} scenario S {} find instance Pick in S }`};
        const raw=session.execute(JSON.stringify(request));
        const accepted=await receiptResult({raw,presentation_sha256:await digest(raw)},request);
        const swapped=JSON.parse(raw);
        const artifact=JSON.parse(text(fields(accepted)["instance_artifact"]));
        const entries=artifact.payload.instance.bindings[0].value.value;
        if (entries.length!==2) throw Error("Need two entries to test canonical order");
        entries.reverse();
        artifact.sha256=await digest(JSON.stringify(artifact.payload));
        swapped.report.instance_artifact=JSON.stringify(artifact);
        swapped.report.instance_sha256=await digest(swapped.report.instance_artifact);
        const malformed=JSON.stringify(swapped);
        if (await receiptResult({raw:malformed,presentation_sha256:await digest(malformed)},request)
            .then(()=>true,()=>false)) throw Error("Accepted reversed "+type);
      }
      const verifier=(await api.getTools()).find(t=>t.name==="model_workbench_check_verified");
      if (!verifier) throw Error("Missing verified check tool");
      const savedInstance = text(saved["instance_artifact"]);
      const pinRequest = {...selection,property:"Bad",solver:"auto",instance:savedInstance} satisfies VerifiedCheckToolArguments;
      const pinReply=await api.executeTool(verifier,pinRequest);
      const pinReport=fields(fields(typeof pinReply==="string"?JSON.parse(pinReply):pinReply)["report"]);
      if (pinReport["pin_sha256"]!==await digest(savedInstance) ||
          pinReport["trace"]!==pinned.report.trace) throw Error("Cannot verify exported configuration");
      first.report.trace=pinned.report.trace;
      const swapped=JSON.stringify(first);
      const accepted=await receiptResult({raw:swapped,presentation_sha256:await digest(swapped)},free)
        .then(()=>true,()=>false);
      if (accepted) throw Error("Accepted another configuration's trace");
      const large = (n: number) => ({...args,scenario:"reorderable",include_trace:true,
        source:source.replaceAll("pending","pending"+"x".repeat(n))});
      const exact = await invoke(large(11974));
      if (exact["outcome"] !== "violation" || new TextEncoder().encode(JSON.stringify(exact)).length !== 65536 ||
          (await invoke(large(11975)))["status"] !== "output_limit" ||
          fields((await invoke({...large(11975),include_trace:false}))["stats"])["work"] !== fields(exact["stats"])["work"]) {
        throw Error("Ordinary trace boundary");
      }
      // The wire response carries two extra digests and the presentation
      // receipt. Neither should reduce the user's 64 KiB answer allowance.
      const withBoth = (n: number) => ({...large(n),include_instance:true,property:args.property+"X",
        source:large(n).source.replaceAll(args.property,args.property+"X")});
      const complete=await invoke(withBoth(11838));
      if (complete["outcome"]!=="violation" || !complete["trace"] || !complete["instance_artifact"] ||
          new TextEncoder().encode(JSON.stringify(complete)).length!==65536 ||
          (await invoke(withBoth(11839)))["status"]!=="output_limit") throw Error("Combined artifact boundary");
      // A DAG admits structured search. Its independent Boolean gives projection
      // an unread axis. Rollback admits neither request.
      const dag = {source:"model G { sig V const edges: Rel<V,V> const unused: Bool fact Dag = acyclic(edges) predicate Pick = true scenario S {scope V = exactly 2} find instance Pick in S }",
        scenario:"S",property:"Pick"};
      for (const generation of (["auto","generic","structured","projected"] satisfies CheckOptions["generation"][])) {
        for (const execution of (["auto","enumerate"] as const)) {
          for (const work_limit of ["0","50000"]) {
            const options = {generation,execution,work_limit};
            const answer = await invoke({...dag,...options,include_instance:true});
            const raw = JSON.parse(session.execute(JSON.stringify({operation:"check",...dag,options})));
            if (!raw.ok || answer["instance_artifact"] !== raw.report.instance_artifact ||
                answer["outcome"] !== (work_limit === "0" ? "cutoff" : "instance_found") ||
                answer["status"] !== (work_limit === "0" ? "cutoff" : "checked") ||
                answer["generation"] !== generation || fields(answer["execution"])["mode"] !== execution ||
                fields(answer["stats"])["work"] !== raw.report.stats.work || answer["engine"] !== raw.report.engine ||
                answer["coverage"] !== raw.report.coverage) throw Error("Generation or execution policy lost");
            if (work_limit !== "0" && (answer["engine"] !== (generation === "generic" ? "generic" : "structured") ||
                answer["coverage"] !== (generation === "projected" ? "projected" : "labeled"))) {
              throw Error("Wrong generator or coverage");
            }
          }
        }
      }
      for (const [generation,work_limit,opposite] of ([["structured","17","generic"],["generic","5","structured"]] as const)) {
        const options = {generation,work_limit};
        const {report} = JSON.parse(session.execute(JSON.stringify({operation:"check",...dag,options})));
        if (report.outcome !== "cutoff" || report.engine !== generation || report.stats.candidates_started !== "1" ||
            !generationMatches(generation,report)) throw Error("Expected a cutoff after the first candidate started");
        if (generationMatches(opposite,report)) throw Error("Cutoff hid a swapped generator: "+generation);
      }
      const noUnused = await invoke({...dag,source:dag.source.replace("const unused: Bool ",""),
        generation:"projected",work_limit:"50000"});
      if (noUnused["outcome"] !== "instance_found" || noUnused["coverage"] !== "labeled") {
        throw Error("A fully read model has no axes to project: "+noUnused["status"]);
      }
      for (const generation of (["projected","structured"] as const)) {
        const answer = await invoke({...args,generation});
        if (answer["status"] !== "diagnostic" || answer["kind"] !== "unsupported") throw Error("Silent generator fallback");
      }
      const placement = {source:`model ReplicaPlacement {
    sig Replica
    enum Zone { East, West }
    enum Slot { First, Second }
    const zone: TotalMap<Replica,Zone>
    const slot: TotalMap<Replica,Slot>
    fact SeparateSlots = allDistinct(zone,slot)
    predicate SeparateZones = allDistinct(zone)
    scenario Pair { scope Replica = exactly 2 }
    scenario Trio { scope Replica = exactly 3 }
    find instance SeparateZones in Pair
    find instance SeparateZones in Trio
  }`,property:"SeparateZones"};
      // Three replicas cannot occupy three different zones. Count all ways
      // to place them in four distinct slots, then forget replica names.
      const assignments = [];
      for (let a=0;a<4;a++) for (let b=0;b<4;b++) for (let c=0;c<4;c++) {
        if (new Set([a,b,c]).size === 3) assignments.push([a,b,c]);
      }
      const representatives = new Set(assignments.map(rows => rows.sort().join(",")));
      const keys: CanonicalKeys = ["zone","slot"];
      const reversed: CanonicalKeys = ["slot","zone"];
      for (const options of ([{},{canonical_keys:keys},{canonical_keys:reversed}] satisfies Pick<OrdinaryCheckToolArguments,"canonical_keys">[])) {
        const answer = await invoke({...placement,scenario:"Trio",work_limit:"50000",...options});
        const canonical = !!options.canonical_keys;
        if (answer["outcome"] !== "instance_not_found" ||
            answer["coverage"] !== (canonical ? "representatives" : "labeled") ||
            fields(answer["stats"])["admissible_instances"] !== String(canonical ? representatives.size : assignments.length) ||
            JSON.stringify(answer["canonical_keys"]) !== JSON.stringify(options.canonical_keys)) {
          throw Error("Incorrect replica placement count or identity");
        }
      }
      // Counts alone cannot distinguish the two orders. Derive a tight
      // budget from direct WASM, then check the tool respects both orders.
      const orders = [keys,reversed].map(order => {
        const raw = JSON.parse(session.execute(JSON.stringify({operation:"check",...placement,
          scenario:"Trio",options:{work_limit:"50000",symmetry:{keys:order}}})));
        if (raw.report.outcome !== "instance_not_found") throw Error("Incomplete placement control");
        return {order,work:Number(raw.report.stats.work)};
      });
      const limit = Math.min(...orders.map(row => row.work));
      if (orders[0]?.work === orders[1]?.work) throw Error("Need a placement control that distinguishes key order");
      for (const {order,work} of orders) {
        const answer = await invoke({...placement,scenario:"Trio",canonical_keys:order,work_limit:String(limit)});
        if (answer["outcome"] !== (work === limit ? "instance_not_found" : "cutoff")) {
          throw Error("Canonical key order changed at the completion boundary");
        }
      }
      const pair = {...placement,scenario:"Pair",work_limit:"50000",canonical_keys:keys};
      const placed = await invoke({...pair,include_instance:true});
      const placementReport = JSON.parse(session.execute(JSON.stringify({operation:"check",...placement,
        scenario:"Pair",options:{work_limit:"50000",symmetry:{keys}}})));
      if (placed["outcome"] !== "instance_found" || !placed["instance_artifact"] ||
          placed["instance_artifact"] !== placementReport.report.instance_artifact ||
          (await invoke({...pair,work_limit:"0"}))["status"] !== "cutoff" ||
          (await invoke({...pair,generation:"projected"}))["kind"] !== "unsupported") throw Error("Canonical controls");
      const catalog = {source:packages,scenario:"inferred",property:"VersionClash",work_limit:"5000000"};
      const clash = await invoke({...catalog,canonical_keys:["name","version"]});
      if (clash["outcome"] !== "instance_found" || clash["coverage"] !== "representatives" ||
          (await invoke({...catalog,canonical_keys:["name"]}))["kind"] !== "unsupported") throw Error("Package identity");
      // The only initial state is off. The first flip violates Off in both
      // modes, but only automatic execution uses a certified next state.
      for (const execution of (["auto","enumerate"] as const)) {
        const flip = await invoke({execution,scenario:"S",property:"Off",work_limit:"50000",
          source:"model Switch { var on: Bool init { on == false } action flip() where { on' == not on } invariant Off = not on scenario S {} check Off in S }"});
        if (flip["outcome"] !== "violation" || fields(flip["execution"])["direct_actions"] !== Number(execution === "auto") ||
            fields(flip["execution"])["direct_initialization"] !== (execution === "auto")) throw Error("Wrong relational plan");
      }
      const reference = await invoke({...args,execution:"enumerate"});
      if (reference["outcome"] !== "holds" || fields(reference["execution"])["direct_actions"] !== 0 ||
          fields(reference["execution"])["direct_initialization"] !== false) throw Error("Expected enumerative execution");
    } finally { session.free(); }
  },{source,packages,fair});

  // Substitute a genuine opposite-order result inside the isolated tool.
  const path = "**/workbench/tool-worker.js";
  const reverse = async (route: Route) => {
    const worker = await route.fetch();
    const script = await worker.text();
    await route.fulfill({response:worker,body:script + `
      const executeForCanonicalOrder = WorkbenchSession.prototype.execute;
      WorkbenchSession.prototype.execute = function (text) {
        const request = JSON.parse(text);
        if (request.operation === "check" && request.options?.symmetry?.keys?.join(",") === "name,version") {
          request.options.symmetry.keys.reverse();
          return executeForCanonicalOrder.call(this,JSON.stringify(request));
        }
        return executeForCanonicalOrder.call(this,text);
      };
    `});
  };
  await page.context().route(path,reverse);
  try {
    const answer = await page.evaluate(async source => {
      const api = document.modelContext;
      if (!api) throw Error("Missing WebMCP browser API");
      const tool = (await api.getTools()).find(t => t.name === "model_workbench_check");
      if (!tool) throw Error("Missing ordinary check tool");
      const request = {source,scenario:"inferred",property:"VersionClash",
        work_limit:"5000000",canonical_keys:["name","version"]} satisfies OrdinaryCheckToolArguments;
      const raw = await api.executeTool(tool,request);
      const result: unknown = typeof raw === "string" ? JSON.parse(raw) : raw;
      if (!result || typeof result !== "object" || !("status" in result)) throw Error("Missing canonical result status");
      return result.status;
    },packages);
    if (answer !== "execution_error") throw Error("Accepted a reversed canonical result");
  } finally {
    await page.context().unroute(path,reverse);
  }
}

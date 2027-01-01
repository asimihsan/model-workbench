import {checkScenarios,checkScenarioDrift} from "./check-webmcp-scenarios.mts";
import {checkSummary} from "./check-webmcp-summary.mts";
import {checkColdReduction} from "./check-webmcp-reduction.mts";
// Exercise the browser registration surface against the actual packaged engine.
import {checkSelectedPin} from "./check-webmcp-pair.mts";
import {checkCoverage} from "./check-webmcp-coverage.mts";
import {checkPolicy} from "./check-webmcp-policy.mjs";
import {checkBatch} from "./check-webmcp-batch.mjs";
import {checkRecording} from "./check-webmcp-recording.mts";
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {createRequire} from "node:module";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";
import {readFile} from "node:fs/promises";
import {checkInspectionPin,checkBlockedCalls,checkFairnessHints,checkFairnessTransport} from "./check-webmcp-contrast.mjs";
import {diagramMatches,replayMatches} from "../crates/web/public/tool-evidence.js";
import {checkBundle} from "./check-webmcp-bundle.mts";
import {serveSite} from "./site-server.mjs";

const require = createRequire(new URL("../crates/web/bridge/package.json", import.meta.url));
const {chromium, expect} = require("@playwright/test");
const root = resolve(process.argv[2] ?? "target/site");
const {toolNames} = await import(pathToFileURL(root+"/workbench/webmcp.js"));
const packaged=await import(pathToFileURL(root+"/workbench/pkg/engine.js"));
packaged.initSync({module:await readFile(root+"/workbench/pkg/engine_bg.wasm")});
const selectionSession=new packaged.WorkbenchSession();
try {
  await checkSelectedPin(selectionSession,(await import(pathToFileURL(root+"/workbench/tool-evidence.js"))).receiptResult);
} finally { selectionSession.free(); }
const source = await readFile(root+"/examples/rollback/rollback.model","utf8");
const changed = await readFile(new URL("../crates/workbench/tests/fixtures/behavior-contrast-prefix.model",import.meta.url),"utf8");
const publishing = await readFile(new URL("../examples/structural-proof/publishing.model",import.meta.url),"utf8");
const fair = await readFile(root+"/examples/fair-lock/fair_lock.model","utf8");
const {server,origin} = await serveSite(root);
const browser = await chromium.launch({args:["--enable-features=WebMCP"]});
try {
  await checkColdReduction(browser,origin,source,toolNames.length);
  const page = await browser.newPage();
  const requests = [];
  page.on("request", r => requests.push([r.method(),r.url()]));
  await page.goto(origin+"/nested/site/workbench/?example=fencing");
  await expect(page.locator("#run")).toBeEnabled();
  // Keep a different, locally edited model visible throughout the agent investigation.
  await page.locator("#source-file").setInputFiles({name:"canary.model",mimeType:"text/plain",
    buffer:Buffer.from("// EDITOR_ONLY\n"+source)});
  await expect(page.locator(".cm-content")).toContainText("EDITOR_ONLY");
  await expect.poll(() => page.evaluate(async () => (await document.modelContext.getTools()).map(t=>t.name).sort())).toEqual([...toolNames].sort());
  await checkPolicy(page,source,await readFile(root+"/examples/pip/packages.model","utf8"),fair);
  await checkBatch(page,source);
  await checkScenarios(page,source);
  await checkScenarioDrift(page,source);
  await checkFairnessHints(page,fair);
  await checkInspectionPin(page,fair);
  await checkFairnessTransport(page,fair);
  await checkBundle(page,root);
  await checkRecording(page);
  const backup = await readFile(root+"/workbench/examples/backup-upload.model","utf8");
  await checkSummary(page,source);
  await checkCoverage(page,source,backup);
  const delivery = await readFile(root+"/examples/delivery-policy/order_delivery.model","utf8");
  const garden = await readFile(new URL("../examples/outcome-inventory/garden.model",import.meta.url),"utf8");
  const printShop = await readFile(new URL("../examples/print-shop/print_shop.model",import.meta.url),"utf8");
  const outbox = await readFile(new URL("../examples/transactional-outbox/outbox.model",import.meta.url),"utf8");
  const answers = await page.evaluate(async ({source,changed,fair,publishing,backup,delivery,garden,outbox,printShop}) => {
    const api = document.modelContext;
    const tools = await api.getTools();
    const engine = await import("./pkg/engine.js");
    await engine.default();
    const session = new engine.WorkbenchSession();
    async function invoke(name,args) {
      const tool = tools.find(t => t.name === "model_workbench_"+name);
      const result = await api.executeTool(tool,args);
      const answer = typeof result === "string" ? JSON.parse(result) : result;
      if (!["describe","check"].includes(name)) {
        const {work_limit,...query} = args;
        let request = name === "check_verified" ? {operation:name,...query,options:{work_limit}} : {operation:name,...args};
        if (name==="inspect_reduction" || name==="check_reduced_safety") {
          const {source,classes=[],...selection} = args;
          request = {operation:name,source,request:{...selection,classes}};
        }
        if (name.startsWith("continuation_")) {
          const {selected,limit,...point} = args;
          const command = name === "continuation_choices"
            ? {kind:"choices",limit} : {kind:"check",selected:JSON.parse(selected)};
          request = {operation:"continuation",...point,command};
        }
        const direct = JSON.parse(session.execute(JSON.stringify(request)));
        if (direct.ok ? JSON.stringify(direct.report) !== JSON.stringify(answer.report)
                      : answer.status !== "diagnostic" || answer.kind !== direct.error.kind) {
          throw Error(name+" diverged from direct WASM execution: "+answer.status);
        }
        const digest = await crypto.subtle.digest("SHA-256",new TextEncoder().encode(args.source));
        if (answer.source_sha256 !== new Uint8Array(digest).toHex()) throw Error("Incorrect model identity");
      }
      return answer;
    }
    const args = {source,scenario:"fifo",property:"ConvergedWhenQuiescent",work_limit:"5000000"};
    const order = {source:delivery,scenario:"ScheduledRetry",property:"DeliveredAfterAcceptance",work_limit:"5000000"};
    const inspect = {source:fair,scenario:"Strong",property:"NoStarvation",work_limit:"5000000"};
    {
      const matrix={source:outbox,property:"EventuallyFulfilled",work_limit:"100000",
        scenarios:["WeakRelay","UnscheduledConsumer","ScheduledRelay"]};
      const compared=await invoke("compare_fairness",matrix);
      const {rows,summary}=compared.report.comparison;
      if (compared.status!=="compared" || summary.sufficient.ordinal!==2 ||
          rows.map(r=>r.result.verdict).join()!=="violation,violation,holds") throw Error("Wrong ordered fairness results");
      const partial=await invoke("compare_fairness",{...matrix,reuse_graph:false,work_limit:summary.check_work});
      if(partial.status!=="incomplete" || partial.report.comparison.summary.comparison!=="complete" ||
          partial.report.comparison.rows[0].evidence.status!=="unstarted") throw Error("Invented replay");
      const ranked=await invoke("compare_fairness",{...matrix,coordinates:[[0,1],[1,0],[1,1]]});
      if (ranked.report.comparison.rows.map(r=>r.setting.minimality).join()!=="violates,violates,minimal_among_listed")
        throw Error("Incorrect listed minima");
      const reversed={source:fair,property:"NoStarvation",scenarios:["Strong","Weak"],coordinates:[[1],[0]],work_limit:"100000"};
      const full=await invoke("compare_fairness",reversed);
      const prefix=await invoke("compare_fairness",{...reversed,work_limit:full.report.comparison.rows[0].work});
      const setting=prefix.report.comparison.rows[0].setting;
      if (setting.minimality!=="unresolved_predecessor" || setting.predecessor.ordinal!==1)
        throw Error("Unstarted predecessor cannot establish minimality");
      const repeated=await invoke("compare_fairness",{...matrix,scenarios:["WeakRelay","WeakRelay"]});
      if(repeated.report.comparison.rows[1].ordinal!==1) throw Error("Collapsed repeated scenario");
      if((await invoke("compare_fairness",{...matrix,scenarios:["WeakRelay","SplitWrite"]})).status!=="diagnostic")
        throw Error("Mixed configurations");
    }
    {
      const labeled={...inspect,scenario:"Weak",source:fair.replace(
        "assume all c in Client: weak_fair(release(c))","assume Unlock: all c in Client: strong_fair(release(c))")};
      const pin=(await invoke("check_verified",{...labeled,solver:"auto"})).report.instance_artifact;
      if(typeof pin!=="string") throw Error("No labelled scheduling pin");
      const pinned=await invoke("relax_fairness",{...labeled,instance:pin});
      const edits=pinned.report.relaxation.rows.map(r=>r.edit.operation);
      if(pinned.status!=="compared" || edits.join()!=="baseline,weaken,drop" ||
          pinned.report.relaxation.unlabeled_untested!==1) throw Error("Lost pinned strong rule");
      const request={source:printShop,scenario:"RoutineInspection",property:"AllOrdersPrinted",work_limit:"5000000"};
      const result=await invoke("relax_fairness",request);
      const report=result.report.relaxation;
      if (result.status!=="compared" || report.rows.map(r=>r.assessment.result.verdict).join()!=="holds,violation,holds,violation" ||
          report.rows.slice(1).map(r=>r.edit.label).join()!=="Warmup,BellHandling,LedgerInspection")
        throw Error("Incorrect Print Shop relaxation");
      const short=String(BigInt(report.check_work)+BigInt(report.verified_replay_work)-1n);
      const partial=await invoke("relax_fairness",{...request,work_limit:short});
      if (partial.status!=="incomplete" || partial.report.relaxation.comparison!=="complete" ||
          partial.report.relaxation.evidence!=="partial") throw Error("Missing relaxation replay cutoff");
      for(const [evidence_row,expected] of [[0,"no_violation"],[1,"pair"],[3,"replay_unavailable"],[63,"missing_row"]]) {
        const selection=await invoke("relax_fairness",{...request,work_limit:short,evidence_row});
        const {ordinal,artifact}=selection.report.selected_evidence;
        if(ordinal!==evidence_row || artifact.status!==expected ||
            JSON.stringify(selection.report.relaxation)!==JSON.stringify(partial.report.relaxation))
          throw Error("Selecting evidence changed the comparison");
        if(expected==="pair"){
          const replay=await invoke("replay",{source:artifact.source,trace:artifact.trace,work_limit:request.work_limit});
          if(replay.status!=="valid_replay" || replay.report.lasso.loop_start!==1)
            throw Error("Failed to replay the first scheduling change");
        }
      }
      if ((await invoke("relax_fairness",args)).status!=="diagnostic") throw Error("Accepted non-temporal relaxation");
    }
    const assumptionReply = await invoke("inspect_fairness",inspect);
    const {groups,obligations,work} = assumptionReply.report.assumptions;
    if (assumptionReply.status !== "inspected" || groups.length !== 2 || obligations.length !== 4 ||
        obligations.map(o=>o.strength+":"+o.action).join() !==
          "weak:release,weak:release,strong:acquire,strong:acquire" ||
        JSON.stringify(groups.map(g=>g.obligation_indices)) !== "[[0,1],[2,3]]") throw Error("Incorrect grounded assumptions");
    if ((await invoke("inspect_fairness",{...inspect,work_limit:work})).status !== "inspected" ||
        (await invoke("inspect_fairness",{...inspect,work_limit:String(Number(work)-1)})).kind !== "cutoff" ||
        (await invoke("inspect_fairness",args)).kind !== "unsupported") throw Error("Unverified assumption scope");
    {
      const plan={source:"model Peers { enum Peer { A, B, C } var p: Peer var spare: Bool init { not spare } action pick(x: Peer) when true { p := x spare := not spare } invariant Same = p == p invariant NeverA = p != A scenario S {} check Same in S check NeverA in S }",
        scenario:"S",property:"Same",work_limit:"5000000",classes:[{sort:"Peer",members:["A","B"]}]};
      const choices=await invoke("describe",{source:plan.source,include_reduction_choices:true});
      if(JSON.stringify(choices.reduction_choices)!=='{"Peer":["A","B","C"]}' ||
          "reduction_choices" in await invoke("describe",{source:plan.source})) throw Error("Wrong reduction inventory");
      const mixed=plan.source.replace("A, B, C","A, Pair(Bool), B, C");
      const full=await invoke("describe",{source:mixed,include_action_locations:true,
        include_reduction_choices:true,include_fairness_groups:true});
      if(full.status!=="declared" || JSON.stringify(full.reduction_choices)!=='{"Peer":["A","B","C"]}' ||
          !full.locations?.declarations?.length || JSON.stringify(full.fairness_groups)!=="[null,null]")
        throw Error("Lost reduction choices in combined description");
      const large=plan.source.replace("A, B, C","A, B, C, "+
        Array.from({length:80},(_,i)=>"Peer"+i+"x".repeat(850)).join(", "));
      const limited=await invoke("describe",{source:large,include_reduction_choices:true});
      if(limited.status!=="output_limit" || "reduction_choices" in limited ||
          (await invoke("describe",{source:large})).status!=="declared")
        throw Error("Partial reduction inventory or compact retry failed");
      for (const input of [args,plan]) {
        if ((await invoke("check_reduced_safety",input)).status!=="holds") throw Error("Expected reduced safety");
      }
      const broken={...args,scenario:"reorderable"};
      const failed=await invoke("check_reduced_safety",broken);
      if (failed.status!=="violation" || (await invoke("replay",{source,trace:failed.report.trace,
          work_limit:args.work_limit})).status!=="valid_replay") throw Error("Missing reduced failure");
      const used=failed.report.report.check.result.work.used;
      for (const input of [{...broken,work_limit:String(Number(used)-1)},{...plan,analysis_work_limit:"0"}]) {
        const stopped=await invoke("check_reduced_safety",input);
        if (stopped.status!=="cutoff" || stopped.report.trace!==null) throw Error("Wrong reduced cutoff");
      }
      const {receiptResult}=await import("./tool-evidence.js");
      const hash=async text=>new Uint8Array(await crypto.subtle.digest("SHA-256",new TextEncoder().encode(text))).toHex();
      async function challenge({source,classes=[],...selection},changes) {
        const input={operation:"check_reduced_safety",source,request:{...selection,classes}};
        const baseline=JSON.parse(session.execute(JSON.stringify(input)));
        const read=async reply=>{
          const raw=JSON.stringify(reply);
          return receiptResult({raw,presentation_sha256:await hash(raw)},input);
        };
        await read(baseline);
        for(const [fault,change] of Object.entries(changes)){
          const reply=structuredClone(baseline);
          await change(reply.report,reply.report.report,reply.report.report.check.result);
          let rejected=false;
          try {await read(reply);} catch {rejected=true;}
          if(!rejected) throw Error("Accepted altered reduction: "+fault);
        }
      }
      await challenge(plan,{
        missing:(_,r)=>delete r.binding_execution,
        impossible:(_,r)=>r.binding_execution.prefix_rejections="999",
        classes:(_,r)=>r.request.classes[0].members.reverse(),
        strategy:(_,r)=>delete r.request.binding_strategy
      });
      await challenge({...plan,analysis_work_limit:"0"},{
        exhausted:(_,r,result)=>result.work.used=r.request.work_limit,
        unused:(_,r,result)=>result.work.used=result.work.analysis="0"
      });
      await challenge(broken,{
        trace:async (run,r)=>{
          const t=JSON.parse(run.trace);
          t.payload.witness.steps[0]=null;
          t.sha256=await hash(JSON.stringify(t.payload));
          run.trace=JSON.stringify(t);
          r.trace.sha256=await hash(run.trace);
        },
        failed:(run,r)=>{run.trace=null;r.trace={status:"failed",diagnostic:{message:"missing"}};},
        budget:(_,r)=>r.request.work_limit="4999999",
        identity:(_,r)=>r.source_sha256="0".repeat(64),
        scenario:(_,r)=>r.request.scenario="fifo",
        work:(_,r,result)=>result.work.replay=String(Number(result.work.used)-Number(result.work.analysis)),
        judgement:(_,r,result)=>result.judgement="met",
        representatives:(_,r,result)=>result.representatives="0"
      });
      const ready=await invoke("inspect_reduction",plan);
      if (ready.status!=="ready" || ready.report.decision.required_state.join()!=="p" ||
          ready.report.decision.omitted_state.join()!=="spare") throw Error("Wrong dependency closure");
      for (const [input,status] of [[{...plan,property:"NeverA"},"declined"],[order,"declined"],
        [{...plan,work_limit:ready.report.work},"ready"],[{...plan,work_limit:String(Number(ready.report.work)-1)},"cutoff"],
        [{...plan,analysis_work_limit:"0"},"cutoff"]]) {
        if ((await invoke("inspect_reduction",input)).status!==status) throw Error("Wrong reduction decision");
      }
    }
    const dependencies = await invoke("inspect_property",args);
    const impact = dependencies.report.influence;
    if (dependencies.status !== "inspected" || !impact.upstream_state.includes("pending") ||
        !impact.actions.some(a=>a.name === "publish" && a.writes.some(w=>w.target === "intent"))) {
      throw Error("Missing upstream deployment dependencies");
    }
    if ((await invoke("inspect_property",{...args,work_limit:"0"})).status !== "cutoff" ||
        (await invoke("inspect_property",order)).status !== "unknown") throw Error("Overstated influence");
    const original = await invoke("check_verified",{...order,solver:"auto"});
    const inspectedPin = await invoke("inspect_fairness",{...order,instance:original.report.instance_artifact});
    if (inspectedPin.status !== "inspected") throw Error("Missing pinned assumptions");
    const branch = {...order,instance:original.report.instance_artifact,trace:original.report.trace,through:1};
    const list = await invoke("continuation_choices",{...branch,limit:4});
    if (list.status !== "complete" || list.report.choices.length !== 4) throw Error("Incomplete delivery alternatives "+JSON.stringify(list));
    if ((await invoke("continuation_choices",{...branch,limit:2})).status !== "truncated" ||
        (await invoke("continuation_choices",{...branch,limit:4,work_limit:"0"})).status !== "cutoff" ||
        (await invoke("continuation_choices",{...branch,limit:4,source:delivery+" "})).status !== "diagnostic") throw Error("Missing continuation boundary");
    const first = {...branch,selected:JSON.stringify(list.report.choices[0])};
    if ((await invoke("continuation_check",{...first,work_limit:"0"})).status !== "cutoff" ||
        (await invoke("continuation_check",{...first,instance:"{}"})).status !== "diagnostic") throw Error("Unverified branch");
    const outcomes = [];
    for (const step of list.report.choices) {
      const choice = {...branch,selected:JSON.stringify(step)};
      const result = await invoke("continuation_check",choice);
      outcomes.push(result.status);
      if (result.status === "fair_failure") {
        const replay = await invoke("replay",{source:delivery,trace:result.report.failure_trace,work_limit:order.work_limit});
        if (replay.status !== "valid_replay" || JSON.stringify(replay.report.witness.steps[1]) !== choice.selected) throw Error("Wrong delivery branch");
      }
    }
    if (outcomes.join() !== "discharged,no_fair_failure,fair_failure,fair_failure") throw Error("Unexpected delivery results "+outcomes);
    // Two real failures have the same selected stutter but different retained prefixes.
    const {continuationMatches} = await import("./tool-evidence.js");
    async function stutterAt(point) {
      const options = await invoke("continuation_choices",{...point,limit:64});
      return JSON.stringify(options.report.choices.find(step => step.action === "@stutter"));
    }
    async function extend(through) {
      const initial = await invoke("continuation_check",{...branch,through,selected:await stutterAt({...branch,through})});
      const point = {...branch,trace:initial.report.failure_trace,through:3};
      const next = await invoke("continuation_check",{...point,selected:await stutterAt(point)});
      if (next.status !== "fair_failure") throw Error("Expected a repeatable failed branch");
      const replayed = await invoke("replay",{source:delivery,trace:next.report.failure_trace,work_limit:order.work_limit});
      if (replayed.status !== "valid_replay") throw Error("Branch replay failed");
      return {point,next,steps:replayed.report.witness.steps};
    }
    const left = await extend(1), right = await extend(2);
    if (JSON.stringify(left.steps[3]) !== JSON.stringify(right.steps[3]) ||
        JSON.stringify(left.steps.slice(0,3)) === JSON.stringify(right.steps.slice(0,3))) throw Error("Need different histories and the same step");
    const swapped = {...left.next.report,failure_trace:right.next.report.failure_trace};
    if (continuationMatches({...left.point,command:{kind:"check",selected:left.next.report.selected}},
        swapped, left.next.report.trace_sha256,left.next.source_sha256)) throw Error("Accepted a different failure prefix");
    const upload = {source:backup,scenario:"Standard",property:"BackupFinishes",work_limit:"5000000"};
    const coverage = await invoke("pending_coverage",upload);
    const drop = coverage.report.rows.find(row=>row.action==="connectionDrops");
    if (!coverage.report.exhaustive || drop.named!=="1" || drop.pending!=="0") throw Error("Wrong drop timing");
    if ((await invoke("pending_coverage",{...upload,work_limit:"1"})).status!=="cutoff") throw Error("Missing cutoff");
    await invoke("pending_coverage",args);
    const predicate = "Y".repeat(177);
    const generated = "model Demo { predicate "+predicate+" = true " +
      Array.from({length:270},(_,i)=>"scenario S"+i+" {} find instance "+predicate+" in S"+i).join(" ")+" }";
    const pair = {source,mode:"behavior",baseline:"reorderable",alternative:"fifo",property:args.property,work_limit:args.work_limit};
    const blockedArgs = {...args,source:source.replace("when queueCanTake(", "when false and queueCanTake(")};
    const blockedCoverage = await invoke("invariant_coverage",blockedArgs);
    const repaired = await invoke("contrast",pair);
    const trace = repaired.report.baseline.replay.trace;
    const replay = {source,trace,work_limit:args.work_limit};
    const expanded = await invoke("replay_diagram",{...replay,detail:"full"});
    if (!expanded.report.mermaid.includes("order=Reorderable") ||
        !expanded.report.mermaid.includes("initial<br/>published=")) throw Error("Missing starting assumptions");
    const envelope = JSON.parse(trace);
    const positional = JSON.stringify([envelope.version,envelope.sha256,Object.values(envelope.payload)]);
    const fairPair = {...pair,source:fair,mode:"fairness",baseline:"Weak",alternative:"Strong",property:"NoStarvation"};
    const fairness = await invoke("contrast",fairPair);
    const fairReplay = await invoke("replay",{...replay,source:fair,trace:fairness.report.baseline.replay.trace,explain_fairness:true});
    const diagnose = guard_work_limit => invoke("replay",{...replay,source:fair,
      trace:fairness.report.baseline.replay.trace,explain_fairness:true,guard_work_limit});
    const guardCutoff = await diagnose("0");
    const full = await diagnose("100000");
    if (guardCutoff.status !== "valid_replay" || !guardCutoff.report.guards.exhausted ||
        guardCutoff.report.guards.edges[0].evidence.status !== "cutoff" ||
        full.report.guards.exhausted || full.report.work !== fairReplay.report.work ||
        Object.hasOwn(fairReplay.report,"guards")) throw Error("Guard work changed replay");
    const originalLoop = JSON.parse(fairness.report.baseline.replay.trace);
    const loopSteps = originalLoop.payload.witness.steps;
    const one = 4;
    if (originalLoop.payload.lasso.loop_start !== 1 || loopSteps.length!==7 ||
        JSON.stringify(loopSteps.slice(1,4))!==JSON.stringify(loopSteps.slice(4))) throw Error("Fair Lock fixture changed");
    loopSteps.push(...loopSteps.slice(originalLoop.payload.lasso.loop_start));
    originalLoop.sha256 = new Uint8Array(await crypto.subtle.digest("SHA-256",
      new TextEncoder().encode(JSON.stringify(originalLoop.payload)))).toHex();
    const doubled = {...replay,source:fair,trace:JSON.stringify(originalLoop)};
    const shorter = await invoke("shorten_loop",doubled);
    if (shorter.status !== "shortened" || shorter.report.outcome.retained_steps!==one ||
        shorter.report.outcome.original_steps!==loopSteps.length) throw Error("Wrong shortened loop");
    const again = {...doubled,trace:shorter.report.outcome.trace};
    const kept = JSON.parse(again.trace).payload;
    if (JSON.stringify(kept.lasso)!==JSON.stringify(originalLoop.payload.lasso) ||
        JSON.stringify(kept.witness.steps)!==JSON.stringify(loopSteps.slice(0,one))) throw Error("Changed retained prefix");
    if ((await invoke("replay",again)).status!=="valid_replay" ||
        (await invoke("shorten_loop",again)).status!=="unchanged" ||
        (await invoke("shorten_loop",{...doubled,work_limit:"0"})).status!=="cutoff" ||
        (await invoke("shorten_loop",replay)).status!=="diagnostic") throw Error("Incorrect loop evidence");
    const rules = fairReplay.report.fairness.rules;
    const edges = fairReplay.report.disabling_edges;
    const waiting = rules.findIndex(r=>r.action==="acquire" && r.satisfied_count===0);
    const lost = full.report.guards.edges.filter(edge => edge.rule===waiting);
    if (lost.length!==2 || lost.some(({source,evidence},i)=>source!==[2,5][i] ||
        evidence.status!=="relation_without_changing_successor")) throw Error("Incorrect acquisition diagnosis");
    if (edges.kind!=="replay_disabling_v1" || edges.rules.length!==4 ||
        edges.rules[waiting].count!==2 || JSON.stringify(edges.rules[waiting].sources)!=="[2,5]") {
      throw Error("Missing Fair Lock disabling transitions");
    }
    if (rules.length !== 4 || !rules.some(rule=>rule.action==="acquire" && rule.strength==="weak" &&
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
    const blockedCall = repaired.report.assessment.path.blocked_step.call;
    for (const state of [blockedCall-1,blockedCall]) {
      const step = await invoke("contrast",{...supplied,baseline_trace:trace,state});
      if (step.report.selected_state.alternative_reached !== (state < blockedCall)) throw Error("Rollback guide lost the blocked call");
    }
    const stopped = await invoke("contrast",{...supplied,work_limit:"0"});
    if (stopped.status !== "cutoff" || stopped.report.baseline.replay !== null ||
        stopped.report.selected_state.alternative_reached !== null) throw Error("Replay cutoff treated as verified");
    const schedule = {...pair,source:changed,baseline:"A",alternative:"B",property:"Safe"};
    const discovery = await invoke("contrast",schedule);
    const path = {...schedule,baseline_trace:discovery.report.baseline.replay.trace};
    const compared = [];
    for (const state of [0,1,2,3,4]) {
      const current = await invoke("contrast",{...path,state});
      const position = current.report.selected_state;
      if (position.state !== state || position.alternative_reached !== [true,true,true,false,null][state] ||
          current.report.alternative.result.outcome !== "violation") throw Error("Wrong alternative state "+state);
      if (state === 1 && (position.incoming_call.action !== "one" || position.difference.changes[0].name !== "bad")) throw Error("Lost policy change");
      compared.push(current);
    }
    const {contrastMatches: accepts} = await import("./tool-evidence.js");
    // Exercise every whole-work cutoff around replay, assessment and independent search.
    const located = ("// 📬 action deliver\n"+source).replace(/\r?\n/g,"\r\n");
    const compact = await invoke("describe",{source:located});
    const disabled = await invoke("describe",{source:located,include_action_locations:false});
    if ("locations" in compact || JSON.stringify(compact)!==JSON.stringify(disabled)) throw Error("Compact describe changed");
    const discoveryArgs = {source:located,include_action_locations:true};
    const discoveryReply = await invoke("describe",discoveryArgs);
    const directLocations = JSON.parse(session.execute(JSON.stringify({
      operation:"describe",include_variables:true,...discoveryArgs,
    }))).report.locations;
    const {locations,...summaryFields} = discoveryReply;
    const originalHash = new Uint8Array(await crypto.subtle.digest("SHA-256",new TextEncoder().encode(located))).toHex();
    if (summaryFields.status!=="declared" || summaryFields.source_sha256!==originalHash ||
        JSON.stringify(summaryFields)!==JSON.stringify(compact)) throw Error("Changed discovery fields");
    const matches = rows => session.matches_action_locations(located,JSON.stringify(rows));
    const altered = structuredClone(locations);
    altered.declarations.find(d=>d.target.kind==="action").target.assignments[0].expression.start++;
    const positionalLocation = structuredClone(locations);
    const action = positionalLocation.declarations.find(d=>d.target.kind==="action");
    action.name = [action.name.start,action.name.end];
    if (!matches(locations) || matches(positionalLocation) || matches(altered) || matches({...locations,declarations:[]}) ||
        matches({...locations,declarations_sha256:[locations.declarations_sha256]})) throw Error("Unverified action inventory");
    if (locations?.schema!=="model-workbench/editor-locations/v2" ||
        locations.source_sha256!==compact.source_sha256 ||
        JSON.stringify(locations)!==JSON.stringify(directLocations)) throw Error("Location identity mismatch");
    const raw = new TextEncoder().encode(located);
    const slice = span => new TextDecoder("utf-8",{fatal:true}).decode(raw.slice(span.start,span.end));
    const call = locations.declarations.find(row=>row.target.kind==="action" && slice(row.name)==="deliver");
    if (slice(call.target.guard)!=="queueCanTake(pending, id, order == Fifo)" ||
        slice(call.target.assignments[1].variable)!=="running" ||
        slice(call.target.assignments[1].expression)!=="put(running, payload(id).to, payload(id).release)") {
      throw Error("Lost Rollback source locations");
    }
    const many = "model Many { var x: Bool init { x } "+
      Array.from({length:360},(_,i)=>"action tick"+i+"() when x { x := x }").join("\n")+" }";
    const limited = await invoke("describe",{source:many,include_action_locations:true});
    if (limited.status!=="output_limit" || "locations" in limited ||
        (await invoke("describe",{source:many})).status!=="declared") throw Error("Partial or unbounded locations");
    const variables = (await invoke("describe",{source:changed})).variables;
    if (JSON.stringify(variables) !== '["phase","bad"]') throw Error("Variable discovery order");
    const observed = {...path,observables:["bad","phase"]};
    const watched = await invoke("contrast",observed);
    const summary = watched.report.assessment.observations;
    if (summary.compared_states !== 3 || summary.scheduled_states !== 4 ||
        summary.variables[0].first_different_state !== 1 || summary.variables[0].last_state_differs !== false ||
        summary.variables[1].differing_states !== 0) throw Error("Wrong aligned prefix");
    for (const mutate of [
      r=>r.assessment.path.blocked_step.source_state=0,
      r=>r.observables.reverse(),r=>r.assessment.observations.variables.reverse(),
      r=>r.assessment.observations.variables[1].last_state_differs=true,
      r=>r.assessment.observations.compared_states=4,r=>delete r.assessment.observations
    ]) {
      const invalid = structuredClone(watched.report);
      mutate(invalid);
      if (accepts(observed,invalid,discovery.source_sha256,session)) throw Error("Contradictory observations");
    }
    for (const query of [schedule,path,observed,{...schedule,observables:observed.observables}]) {
      const input = {...query,operation:"contrast",state:1};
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
    function reject(input, result, mutate) {
      const report = structuredClone(result.report);
      mutate(report);
      if (accepts(input,report,result.source_sha256)) throw Error("Accepted altered comparison "+mutate);
    }
    for (const change of [
      r=>r.selected_state.baseline=compared[2].report.selected_state.baseline,
      r=>r.selected_state.incoming_call=compared[2].report.selected_state.incoming_call,
      r=>r.selected_state.difference.state=2, r=>r.selected_state.difference=null,
      r=>r.alternative.replay=r.baseline.replay, r=>r.baseline.replay.calls=0, r=>r.baseline.replay.trace+=" ",
      r=>r.baseline.origin="search", r=>r.baseline.result=discovery.report.baseline.result,
      r=>r.selected_state.state=2, r=>r.selected_state.alternative_reached=null
    ]) reject({...path,state:1},compared[1],change);
    for (const first of [null,2]) {
      reject({...path,state:1},compared[1],r=>r.assessment.path.first_different_state=first);
    }
    reject({...path,state:3},compared[3],r=>r.selected_state.alternative_reached=true);
    const pin = await invoke("check_verified",{source:fair,scenario:"Weak",property:"NoStarvation",solver:"auto",work_limit:args.work_limit});
    const fairSelection = {...fairPair,instance:pin.report.instance_artifact,baseline_trace:pin.report.trace,state:0};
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
    const variants = [];
    for (const scenario of ["On","Off"]) {
      const found = await invoke("check_verified",{...policy,scenario,solver:"auto"});
      const query = {...policy,mode:"fairness",baseline:"Free",alternative:"Weak",instance:found.report.instance_artifact};
      const result = await invoke("contrast",query);
      if (result.report.alternative.result.outcome !== (scenario === "On" ? "holds" : "violation")) throw Error("Wrong pinned progress");
      variants.push({query,result});
    }
    for (const [a,b] of [[0,1],[1,0]]) {
      const {query,result} = variants[a];
      reject(query,result,r=>r.alternative=variants[b].result.report.alternative);
      reject(query,result,r=>{
        const {result,replay} = variants[b].result.report.alternative;
        Object.assign(r.alternative,{result,replay});
      });
      reject(variants[b].query,result,r=>r.instance=variants[b].result.report.instance);
    }
    const structural = {source:publishing,scenario:"S",property:"Valid",solver:"auto",work_limit:args.work_limit};
    const verified = await invoke("check_verified",structural);
    const pinned = {...structural,instance:verified.report.instance_artifact};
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
      await invoke("contrast",{...pair,work_limit:String(BigInt(repaired.report.work)-1n)}),
      await invoke("contrast",{...pair,mode:"fairness"}),
      await invoke("contrast",{...fairPair,mode:"behavior"}),
      await invoke("replay",{...replay,trace:" "+trace+" "}),
      await invoke("replay_diagram",replay),
      await invoke("replay_diagram",{...replay,source:fair,trace:fairness.report.baseline.replay.trace}),
      await invoke("replay_diagram",{...replay,trace:positional}),
      await invoke("replay_diagram",{...replay,source:source+" "}),
      await invoke("replay_diagram",{...replay,work_limit:"0"}),
      await invoke("replay",{...replay,trace:positional}),
      await invoke("replay",{...replay,source:fair,trace:fairness.report.baseline.replay.trace}),
      await invoke("replay",{...replay,trace:JSON.stringify(Object.values(envelope))}),
      await invoke("replay",{...replay,trace:JSON.stringify({...envelope,payload:Object.values(envelope.payload)})}),
      await invoke("invariant_coverage",args),
      blockedCoverage,
      await invoke("invariant_coverage",{...blockedArgs,work_limit:String(BigInt(blockedCoverage.report.work)-1n)}),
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
      await invoke("replay",{...replay,trace:behavior.report.trace})
    ];
  },{source,changed,fair,publishing,backup,delivery,garden,outbox,printShop});
  const [description,fifo,broken,zero,missing,large,oversized,allocation,
    interrupted,fixed,replayed,stale,limited,reverse,different,fairness,shortReplay,partial,incompatible,failed,
    padded,drawing,loop,oldDrawing,edited,short,legacy,lasso,legacyEnvelope,legacyPayload,
    exercised,blocked,unfinished,violated,nonInvariant,folded,
    verified,pinned,invalidSolver,stalePin,impossible,limitedProof,behavior,reproduced] = answers;
  assert.equal(verified.status,"checked");
  assert.equal(verified.report.result.solver.selected,"owned");
  assert.equal(verified.report.result.verdict,"holds");
  assert.deepEqual(verified.report.result.evidence.basis,{kind:"checked_contradiction",phase:"target"});
  assert.equal(pinned.report.result.solver.reason,"pinned_configuration");
  assert.equal(pinned.report.result.verdict,"holds");
  assert.equal(pinned.report.pin_sha256, createHash("sha256").update(verified.report.instance_artifact).digest("hex"));
  assert(!Object.hasOwn(verified.report,"pin_sha256"));
  assert.equal(invalidSolver.kind,"unsupported");
  assert.equal(stalePin.status,"diagnostic");
  assert.equal(impossible.report.result.verdict,"no_admissible_configuration");
  assert.equal(impossible.report.result.evidence.basis.phase,"facts");
  assert.equal(limitedProof.status,"cutoff");
  assert.equal(limitedProof.report.result.evidence.basis.kind,"incomplete");
  assert.equal(behavior.report.result.verdict,"violation");
  assert.equal(reproduced.status,"valid_replay");
  for (const [answer,states,seen] of [[exercised,"6",true],[blocked,"3",false]]) {
    assert.equal(answer.status,"checked");
    assert.equal(answer.report.verdict,"holds");
    assert.equal(answer.report.states,states);
    assert.equal(answer.report.branches.exhaustive,true);
    assert.deepEqual(answer.report.branches.sites[0].entered,[true,seen]);
    assert.equal(answer.report.actions.rows.find(row=>row.action==="deliver").finding,seen?"changing":"disabled");
  }
  assert.equal(unfinished.status,"cutoff");
  assert.equal(unfinished.report.branches.exhaustive,false);
  assert.equal(unfinished.report.actions.rows.find(row=>row.action==="deliver").finding,"unknown");
  assert.equal(violated.report.verdict,"violation");
  assert.equal(violated.report.actions.exhaustive,false);
  assert.equal(nonInvariant.status,"diagnostic");
  assert.equal(folded.status,"checked");
  assert.equal(folded.report.verdict,"holds");
  assert.equal(folded.report.branches.status,"unsupported");
  assert.equal(folded.report.actions.exhaustive,true);
  assert.equal(drawing.status,"replayed_diagram");
  assert.equal(drawing.report.steps,4);
  assert.equal(drawing.report.work,replayed.report.work);
  assert.equal(loop.report.steps,7);
  assert.match(loop.report.mermaid,/loop /);
  assert.equal(oldDrawing.report.mermaid,drawing.report.mermaid);
  assert.equal(edited.kind,"invalid_replay");
  assert.equal(short.kind,"cutoff");
  for (const change of [{steps:3},{source_sha256:""},{mermaid:""},{work:"5000001"},{lasso:{}}]) {
    assert.equal(diagramMatches({...drawing.report,...change},fixed.report.baseline.replay.trace,
      fixed.source_sha256,replayed.report.trace_sha256,"5000000"),false);
  }
  assert.equal(partial.status,"cutoff");
  assert.equal(partial.report.assessment.path.status,"blocked");
  assert.equal(partial.report.alternative.result.outcome,"cutoff");
  assert.equal(incompatible.kind,"unsupported");
  assert.equal(failed.status,"error");
  assert.equal(failed.report.alternative.search_status,"unstarted");
  assert.equal(padded.status,"valid_replay");
  assert.notEqual(padded.report.trace_sha256,replayed.report.trace_sha256);
  for (const receipt of [legacy,legacyEnvelope,legacyPayload]) assert.equal(receipt.status,"valid_replay");
  assert.equal(lasso.report.witness.steps.length,7);
  assert(lasso.report.lasso);
  checkBlockedCalls(fixed,interrupted);
  for (const corrupt of [r=>r.selection={}, r=>delete r.witness.initial, r=>r.witness.steps.pop(), r=>r.selection.scenario="fifo"]) {
    const copy = structuredClone(replayed.report);
    corrupt(copy);
    assert.equal(replayMatches(copy,fixed.report.baseline.replay.trace,replayed.source_sha256,
      replayed.report.trace_sha256,"5000000"),false);
  }
  assert.equal(fixed.status,"complete");
  assert.equal(fixed.report.assessment.path.status,"blocked");
  assert.equal(fixed.report.alternative.result.outcome,"holds");
  assert.equal(replayed.status,"valid_replay");
  assert.equal(replayed.report.witness.steps.length,4);
  assert.equal(replayed.report.trace_sha256,createHash("sha256").update(fixed.report.baseline.replay.trace).digest("hex"));
  assert.equal(stale.kind,"invalid_replay");
  assert.equal(limited.status,"cutoff");
  assert.equal(limited.report.baseline.replay,null);
  assert.equal(reverse.report.assessment.disposition,"no_baseline_violation");
  assert.equal(different.report.assessment.path.blocked_step.call,3);
  assert.equal(different.report.alternative.result.outcome,"violation");
  assert.equal(different.report.alternative.replay.calls,1);
  assert.equal(fairness.report.assessment.disposition,"excluded_by_fairness");
  assert.equal(fairness.report.alternative.result.outcome,"holds");
  assert.equal(shortReplay.kind,"cutoff");
  assert.equal(description.queries.length,4);
  assert.equal(fifo.outcome,"holds");
  assert.equal(fifo.stats.states,"6");
  assert.equal(broken.outcome,"violation");
  assert.equal(zero.status,"cutoff");
  assert.equal(zero.outcome,"cutoff");
  assert.equal(zero.stats.work,"0");
  assert.equal(allocation.status,"diagnostic");
  assert.equal(allocation.kind,"cutoff");
  assert.equal(missing.status,"diagnostic");
  assert.equal(large.queries.length,270);
  assert.equal(oversized.status,"output_limit");
  for (const result of answers) {
    assert(Buffer.byteLength(JSON.stringify(result)) <= 65536);
    assert(!JSON.stringify(result).includes("EDITOR_ONLY"));
  }
  for (const result of answers.slice(0,5)) {
    assert.equal(result.source_sha256, createHash("sha256").update(source).digest("hex"));
  }
  await expect(page.locator(".cm-content")).toContainText("EDITOR_ONLY");
  assert(requests.every(([method,url])=>method==="GET" && new URL(url).origin===origin && !url.includes("EDITOR_ONLY")));
  console.log("WebMCP",browser.version(), "native discovery, isolation, finite results and response limits passed");
} finally {
  await browser.close();
  server.close();
}

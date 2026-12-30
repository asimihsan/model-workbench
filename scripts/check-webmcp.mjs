// Exercise the browser registration surface against the actual packaged engine.
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {createRequire} from "node:module";
import {resolve} from "node:path";
import {readFile} from "node:fs/promises";
import {contrastMatches,diagramMatches,replayMatches} from "../crates/web/public/tool-evidence.js";
import {serveSite} from "./site-server.mjs";

const require = createRequire(new URL("../crates/web/bridge/package.json", import.meta.url));
const {chromium, expect} = require("@playwright/test");
const root = resolve(process.argv[2] ?? "target/site");
const source = await readFile(root+"/examples/rollback/rollback.model","utf8");
const changed = await readFile(new URL("../crates/workbench/tests/fixtures/behavior-contrast-prefix.model",import.meta.url),"utf8");
const publishing = await readFile(new URL("../examples/structural-proof/publishing.model",import.meta.url),"utf8");
const fair = await readFile(root+"/examples/fair-lock/fair_lock.model","utf8");
const {server,origin} = await serveSite(root);
const browser = await chromium.launch({args:["--enable-features=WebMCP"]});
try {
  const page = await browser.newPage();
  const requests = [];
  page.on("request", r => requests.push([r.method(),r.url()]));
  await page.goto(origin+"/nested/site/workbench/?example=fencing");
  await expect(page.locator("#run")).toBeEnabled();
  // Keep a different, locally edited model visible throughout the agent investigation.
  await page.locator("#source-file").setInputFiles({name:"canary.model",mimeType:"text/plain",
    buffer:Buffer.from("// EDITOR_ONLY\n"+source)});
  await expect(page.locator(".cm-content")).toContainText("EDITOR_ONLY");
  await expect.poll(() => page.evaluate(async () => (await document.modelContext.getTools()).length)).toBe(10);
  const backup = await readFile(root+"/workbench/examples/backup-upload.model","utf8");
  const delivery = await readFile(root+"/examples/delivery-policy/order_delivery.model","utf8");
  const answers = await page.evaluate(async ({source,changed,fair,publishing,backup,delivery}) => {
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
    const original = await invoke("check_verified",{...order,solver:"auto"});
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
    const envelope = JSON.parse(trace);
    const positional = JSON.stringify([envelope.version,envelope.sha256,Object.values(envelope.payload)]);
    const fairPair = {...pair,source:fair,mode:"fairness",baseline:"Weak",alternative:"Strong",property:"NoStarvation"};
    const fairness = await invoke("contrast",fairPair);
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
      repaired,
      await invoke("replay",replay),
      await invoke("replay",{...replay,source:source+" "}),
      await invoke("contrast",{...pair,work_limit:"0"}),
      await invoke("contrast",{...pair,baseline:"fifo",alternative:"reorderable"}),
      await invoke("contrast",{...pair,source:changed,baseline:"A",alternative:"B",property:"Safe"}),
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
  },{source,changed,fair,publishing,backup,delivery});
  const [description,fifo,broken,zero,missing,large,oversized,allocation,
    fixed,replayed,stale,limited,reverse,different,fairness,shortReplay,partial,incompatible,failed,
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
  const request = {mode:"behavior",baseline:"reorderable",alternative:"fifo",property:"ConvergedWhenQuiescent",work_limit:"5000000"};
  for (const corrupt of [
    r=>delete r.assessment, r=>delete r.alternative.result, r=>r.alternative.result.outcome="unknown",
    r=>r.alternative.result.selection.scenario="reorderable", r=>r.baseline.result.stats.work="5000001"
  ]) {
    const copy = structuredClone(fixed.report);
    corrupt(copy);
    assert.equal(contrastMatches(request,copy,fixed.source_sha256),false);
  }
  for (const corrupt of [r=>r.selection={}, r=>delete r.witness.initial, r=>r.selection.scenario="fifo"]) {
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

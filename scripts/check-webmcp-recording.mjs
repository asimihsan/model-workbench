// Recorded Durable Inbox submit and delivery prefixes, checked by the native CLI.
// See check-browser-source-load.spec.mjs for independent live fixture generation.
import {createHash} from "node:crypto";
import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {recordingMatches} from "../crates/web/public/tool-evidence.js";

export async function checkRecording(page) {
  const read = path => readFile(new URL(path,import.meta.url),"utf8");
  const source = (await read("../examples/durable-inbox/durable_inbox.model")).replace("  scenario Safe",[
    "  temporal AppliedAfterSubmit = all r in Request:",
    "    always((r in requests and applications[r] == Never) implies eventually(applications[r] != Never))",
    "  check AppliedAfterSubmit in Safe",
    "  scenario Safe"
  ].join("\n"));
  const reports = await Promise.all([1,2].map(n=>read("./recording-controls/through-"+n+".json")));
  const grounding = [{name:"r",value:{kind:"atom",value:{sort:"Request",name:"First"}}}];
  const inputs = reports.map(recording_report=>({source,recording_report,property:"AppliedAfterSubmit",
    grounding:JSON.stringify(grounding),work_limit:"5000000"}));
  const raw = {
    source:await read("../examples/durable-inbox/durable_inbox.model"),
    scenario:"Safe",work_limit:"5000000",mapping_kind:"observation",
    mapping:await read("../examples/durable-inbox/recordings/mapping.json")
  };
  const recordings = await Promise.all(["atomic","volatile_after_restart","observation_timeout"].map(
    id=>read("../examples/durable-inbox/recordings/"+id+".recording.json")));
  // Add a monitor to the model, preserving the actual SQLite observations.
  const monitored = source.replace("check AppliedAfterSubmit in Safe","check AppliedAfterSubmit in Split");
  const capture = JSON.parse(await read("../examples/durable-inbox/recordings/operation.recording.json"));
  capture.source_sha256 = createHash("sha256").update(monitored).digest("hex");
  const operationInput = {...raw,source:monitored,scenario:"Split",mapping_kind:"operation",
    mapping:await read("../examples/durable-inbox/recordings/operation.mapping.json"),
    recording:JSON.stringify(capture)};
  const results = await page.evaluate(async ({inputs,raw,recordings,operationInput})=>{
    const api = document.modelContext;
    const tools = await api.getTools();
    const engine = await import("./pkg/engine.js");
    await engine.default();
    const session = new engine.WorkbenchSession();
    async function run(operation, args) {
      const request = {operation,...args};
      if (args.grounding) request.grounding = JSON.parse(args.grounding);
      const expected = JSON.parse(session.execute(JSON.stringify(request)));
      const raw = await api.executeTool(tools.find(t=>t.name==="model_workbench_"+operation),args);
      const answer = typeof raw === "string" ? JSON.parse(raw) : raw;
      if (expected.ok ? JSON.stringify(answer.report)!==JSON.stringify(expected.report) :
          answer.status!=="diagnostic" || answer.kind!==expected.error.kind) {
        throw Error(operation+" differs from direct WASM: "+answer.status);
      }
      return answer;
    }
    const checked = [];
    for (const recording of recordings) checked.push(await run("check_recording",{...raw,recording}));
    checked.push(await run("check_recording",{...raw,recording:recordings[0],mapping:raw.mapping+" "}));
    const [first,second] = inputs;
    const operation = await run("check_recording",operationInput);
    const observed = await run("recording_response",{...first,source:operationInput.source,
      recording_report:JSON.stringify(operation.report)});
    const pending = await run("recording_response",first);
    const done = await run("recording_response",second);
    const future = await run("recording_continuation",{...first,trigger:1});
    const discharged = await run("recording_continuation",{...second,trigger:1});
    const replay = await run("replay",{source:first.source,trace:future.report.outcome.trace,work_limit:first.work_limit});
    const cutoff = await run("recording_response",{...first,work_limit:"0"});
    const stale = await run("recording_response",{...first,source:first.source+"\n"});
    const below = (...charges) => String(charges.reduce((sum,n)=>sum+BigInt(n),0n)-1n);
    const partial = await run("recording_response",{...second,
      work_limit:below(done.report.setup_work,done.report.replay_work,done.report.observation_work)});
    const stopped = await run("recording_continuation",{...first,trigger:1,
      work_limit:below(future.report.setup_work,future.report.continuation_work)});
    const later = await run("recording_continuation",{...first,trigger:2});
    return {pending,done,future,discharged,replay,cutoff,stale,partial,stopped,later,checked,operation,observed};
  },{inputs,raw,recordings,operationInput});
  assert.equal(results.operation.status,"matched");
  assert.deepEqual(results.operation.report.result.command_ends,[1,3]);
  assert.equal(results.observed.status,"observed");
  assert.deepEqual(results.observed.report.obligations,[{triggered_at:1,responded_at:2}]);
  assert.deepEqual(results.checked.map(r=>r.status),["matched","mismatch","unresolved","diagnostic"]);
  assert.equal(results.checked[1].report.result.step,2);
  assert.equal(results.checked[2].report.result.reason,"interrupted");
  const {pending,done,future,discharged,replay,cutoff,stale} = results;
  assert.equal(pending.status,"observed");
  assert.deepEqual(pending.report.obligations,[{triggered_at:1,responded_at:null}]);
  assert.equal(done.status,"observed");
  assert.deepEqual(done.report.obligations,[{triggered_at:1,responded_at:2}]);
  assert.equal(future.status,"fair_failure");
  assert.equal(discharged.status,"discharged");
  assert.equal(replay.status,"valid_replay");
  assert.equal(cutoff.kind ?? cutoff.status,"cutoff");
  assert.equal(stale.status,"diagnostic");
  assert.equal(results.partial.status,"cutoff");
  assert.equal(results.partial.report.observed_states,2);
  assert.deepEqual(results.partial.report.obligations,pending.report.obligations);
  assert.equal(results.stopped.status,"cutoff");
  assert.equal(results.later.status,"not_yet_triggered");
  const digest = async text => new Uint8Array(await crypto.subtle.digest("SHA-256",
    new TextEncoder().encode(text))).toHex();
  const mutations = [
    t=>delete t.version, t=>delete t.sha256, t=>t.sha256=null, t=>t.payload.model="Other",
    t=>t.payload.witness.steps[0].action="other", t=>t.payload.witness.steps[1]=null,
    t=>t.payload.witness.steps.at(-1).destination=[]
  ];
  for (const mutate of mutations) {
    const altered = JSON.parse(future.report.outcome.trace);
    mutate(altered);
    if (altered.sha256) altered.sha256 = await digest(JSON.stringify(altered.payload));
    assert(!await recordingMatches({...inputs[0],operation:"recording_continuation",grounding,trigger:1},
      {...future.report,outcome:{status:"fair_failure",trace:JSON.stringify(altered)}},
      future.report.source_sha256,future.report.recording_report_sha256,digest,"DurableInbox"));
  }
  for (const [operation,{report}] of [["recording_response",pending],["recording_continuation",future]]) {
    const request = {...inputs[0],operation,grounding,trigger:1};
    const matches = change => recordingMatches(request,{...report,...change},
      report.source_sha256,report.recording_report_sha256,digest,"DurableInbox");
    assert(await matches({}));
    for (const bad of [{scenario:"other"},{grounding:[]},{property:"other"},{setup_work:"5000000"},
        {recording_report_sha256:done.report.recording_report_sha256},{path_property:"other"},
        ...(operation==="recording_response" ? [{observed_states:1},{cutoff:true},
          {obligations:[{triggered_at:0,responded_at:null},{triggered_at:1,responded_at:1}]},{obligations:[{triggered_at:1,responded_at:0}]}] :
          [{trigger:0},{outcome:{status:"not_yet_triggered"}},{outcome:{status:"unknown"}},{outcome:{status:"discharged",trace:"{}"}}])]) {
      assert(!await matches(bad),JSON.stringify(bad));
    }
  }
}

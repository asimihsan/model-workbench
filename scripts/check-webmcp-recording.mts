// Recorded Durable Inbox submit and delivery prefixes, checked by the native CLI.
// See check-browser-source-load.spec.mts for independent live fixture generation.
import {createHash} from "node:crypto";
import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckRecordingToolArguments} from "@workbench/check-recording-tool-arguments";
import type {RecordingResponseToolArguments} from "@workbench/recording-response-tool-arguments";
import type {RecordingContinuationToolArguments} from "@workbench/recording-continuation-tool-arguments";
import type {ReplayToolArguments} from "@workbench/replay-tool-arguments";

type ToolArguments = {
  check_recording: CheckRecordingToolArguments;
  recording_response: RecordingResponseToolArguments;
  recording_continuation: RecordingContinuationToolArguments;
  replay: ReplayToolArguments;
};

interface BrowserEngine {
  default(): Promise<unknown>;
  WorkbenchSession: new () => {execute(request: string): string; free(): void};
}

function object(value: unknown): Record<string, unknown> {
  assert(value && typeof value === "object" && !Array.isArray(value), "Expected a recording object");
  return value as Record<string, unknown>;
}

function traceSteps(trace: Record<string, unknown>): unknown[] {
  const steps = object(object(trace["payload"])["witness"])["steps"];
  assert(Array.isArray(steps), "Missing recording trace steps");
  return steps;
}

export async function checkRecording(page: Page) {
  const evidence: unknown = await import(new URL("../crates/web/public/tool-evidence.js",import.meta.url).href);
  const recordingMatches = object(evidence)["recordingMatches"];
  assert(typeof recordingMatches === "function", "Missing recording receipt reader");
  const read = (path: string) => readFile(new URL(path,import.meta.url),"utf8");
  const source = (await read("../examples/durable-inbox/durable_inbox.model")).replace("  scenario Safe",[
    "  temporal AppliedAfterSubmit = all r in Request:",
    "    always((r in requests and applications[r] == Never) implies eventually(applications[r] != Never))",
    "  check AppliedAfterSubmit in Safe",
    "  scenario Safe"
  ].join("\n"));
  const reports = await Promise.all([
    read("./recording-controls/through-1.json"),
    read("./recording-controls/through-2.json"),
  ]);
  const grounding = [{name:"r",value:{kind:"atom",value:{sort:"Request",name:"First"}}}];
  const followup = (recording_report: string): RecordingResponseToolArguments =>
    ({source,recording_report,property:"AppliedAfterSubmit",grounding:JSON.stringify(grounding),work_limit:"5000000"});
  const inputs = [followup(reports[0]),followup(reports[1])] as const;
  const raw = {
    source:await read("../examples/durable-inbox/durable_inbox.model"),
    scenario:"Safe",work_limit:"5000000",mapping_kind:"observation",
    mapping:await read("../examples/durable-inbox/recordings/mapping.json")
  } satisfies Omit<CheckRecordingToolArguments,"recording">;
  const recordings = await Promise.all([
    read("../examples/durable-inbox/recordings/atomic.recording.json"),
    read("../examples/durable-inbox/recordings/volatile_after_restart.recording.json"),
    read("../examples/durable-inbox/recordings/observation_timeout.recording.json"),
  ]);
  // Add a monitor to the model, preserving the actual SQLite observations.
  const monitored = source.replace("check AppliedAfterSubmit in Safe","check AppliedAfterSubmit in Split");
  const capture = object(JSON.parse(await read("../examples/durable-inbox/recordings/operation.recording.json")));
  capture["source_sha256"] = createHash("sha256").update(monitored).digest("hex");
  const operationInput = {...raw,source:monitored,scenario:"Split",mapping_kind:"operation",
    mapping:await read("../examples/durable-inbox/recordings/operation.mapping.json"),
    recording:JSON.stringify(capture)} satisfies CheckRecordingToolArguments;
  const results = await page.evaluate(async ({inputs,raw,recordings,operationInput})=>{
    const api = document.modelContext;
    if (!api) throw Error("Missing WebMCP browser API");
    const tools = await api.getTools();
    const path = "./pkg/engine.js";
    const engine = await import(path) as BrowserEngine;
    await engine.default();
    const session = new engine.WorkbenchSession();
    function record(value: unknown): Record<string, unknown> {
      if (!value || typeof value !== "object" || Array.isArray(value)) throw Error("Invalid recording result");
      return value as Record<string, unknown>;
    }
    function decimal(value: unknown): string {
      if (typeof value !== "string") throw Error("Missing recording work charge");
      return value;
    }
    const run = async <Tool extends keyof ToolArguments>(operation: Tool, args: ToolArguments[Tool]) => {
      const request: Record<string, unknown> = {operation,...args};
      const grounding = request["grounding"];
      if (typeof grounding === "string" && grounding) request["grounding"] = JSON.parse(grounding);
      const expected = record(JSON.parse(session.execute(JSON.stringify(request))));
      const tool = tools.find(t=>t.name==="model_workbench_"+operation);
      if (!tool) throw Error("Missing "+operation+" tool");
      const raw = await api.executeTool(tool,args);
      const answer = record(typeof raw === "string" ? JSON.parse(raw) : raw);
      if (expected["ok"] ? JSON.stringify(answer["report"])!==JSON.stringify(expected["report"]) :
          answer["status"]!=="diagnostic" || answer["kind"]!==record(expected["error"])["kind"]) {
        throw Error(operation+" differs from direct WASM: "+answer["status"]);
      }
      return answer;
    };
    try {
      const checked = [
        await run("check_recording",{...raw,recording:recordings[0]}),
        await run("check_recording",{...raw,recording:recordings[1]}),
        await run("check_recording",{...raw,recording:recordings[2]}),
        await run("check_recording",{...raw,recording:recordings[0],mapping:raw.mapping+" "}),
      ] as const;
      const [first,second] = inputs;
      const operation = await run("check_recording",operationInput);
      const observed = await run("recording_response",{...first,source:operationInput.source,
        recording_report:JSON.stringify(operation["report"])});
      const pending = await run("recording_response",first);
      const done = await run("recording_response",second);
      const future = await run("recording_continuation",{...first,trigger:1});
      const discharged = await run("recording_continuation",{...second,trigger:1});
      const futureReport = record(future["report"]);
      const trace = record(futureReport["outcome"])["trace"];
      if (typeof trace !== "string") throw Error("Missing continuation trace");
      const replay = await run("replay",{source:first.source,trace,work_limit:first.work_limit});
      const cutoff = await run("recording_response",{...first,work_limit:"0"});
      const stale = await run("recording_response",{...first,source:first.source+"\n"});
      const below = (...charges: unknown[]) => String(charges.reduce<bigint>((sum,n)=>sum+BigInt(decimal(n)),0n)-1n);
      const doneReport = record(done["report"]);
      const partial = await run("recording_response",{...second,
        work_limit:below(doneReport["setup_work"],doneReport["replay_work"],doneReport["observation_work"])});
      const stopped = await run("recording_continuation",{...first,trigger:1,
        work_limit:below(futureReport["setup_work"],futureReport["continuation_work"])});
      const later = await run("recording_continuation",{...first,trigger:2});
      return {pending,done,future,discharged,replay,cutoff,stale,partial,stopped,later,checked,operation,observed};
    } finally { session.free(); }
  },{inputs,raw,recordings,operationInput});
  assert.equal(results.operation["status"],"matched");
  assert.deepEqual(object(object(results.operation["report"])["result"])["command_ends"],[1,3]);
  assert.equal(results.observed["status"],"observed");
  assert.deepEqual(object(results.observed["report"])["obligations"],[{triggered_at:1,responded_at:2}]);
  assert.deepEqual(results.checked.map(r=>r["status"]),["matched","mismatch","unresolved","diagnostic"]);
  assert.equal(object(object(results.checked[1]["report"])["result"])["step"],2);
  assert.equal(object(object(results.checked[2]["report"])["result"])["reason"],"interrupted");
  const {pending,done,future,discharged,replay,cutoff,stale} = results;
  const pendingReport = object(pending["report"]);
  const doneReport = object(done["report"]);
  const futureReport = object(future["report"]);
  const trace = object(futureReport["outcome"])["trace"];
  assert(typeof trace === "string", "Missing continuation trace");
  assert.equal(pending["status"],"observed");
  assert.deepEqual(pendingReport["obligations"],[{triggered_at:1,responded_at:null}]);
  assert.equal(done["status"],"observed");
  assert.deepEqual(doneReport["obligations"],[{triggered_at:1,responded_at:2}]);
  assert.equal(future["status"],"fair_failure");
  assert.equal(discharged["status"],"discharged");
  assert.equal(replay["status"],"valid_replay");
  assert.equal(cutoff["kind"] ?? cutoff["status"],"cutoff");
  assert.equal(stale["status"],"diagnostic");
  assert.equal(results.partial["status"],"cutoff");
  assert.equal(object(results.partial["report"])["observed_states"],2);
  assert.deepEqual(object(results.partial["report"])["obligations"],pendingReport["obligations"]);
  assert.equal(results.stopped["status"],"cutoff");
  assert.equal(results.later["status"],"not_yet_triggered");
  const digest = (text: string) => createHash("sha256").update(text).digest("hex");
  const mutations: ((trace: Record<string, unknown>) => void)[] = [
    t=>delete t["version"], t=>delete t["sha256"], t=>t["sha256"]=null, t=>object(t["payload"])["model"]="Other",
    t=>object(traceSteps(t)[0])["action"]="other", t=>traceSteps(t)[1]=null,
    t=>object(traceSteps(t).at(-1))["destination"]=[]
  ];
  for (const mutate of mutations) {
    const altered = object(JSON.parse(trace));
    mutate(altered);
    if (altered["sha256"]) altered["sha256"] = digest(JSON.stringify(altered["payload"]));
    assert(!await recordingMatches({...inputs[0],operation:"recording_continuation",grounding,trigger:1},
      {...futureReport,outcome:{status:"fair_failure",trace:JSON.stringify(altered)}},
      futureReport["source_sha256"],futureReport["recording_report_sha256"],digest,"DurableInbox"));
  }
  for (const [operation,report] of [["recording_response",pendingReport],["recording_continuation",futureReport]] as const) {
    const request = {...inputs[0],operation,grounding,trigger:1};
    const matches = async (change: Record<string, unknown>): Promise<unknown> => recordingMatches(request,{...report,...change},
      report["source_sha256"],report["recording_report_sha256"],digest,"DurableInbox");
    assert(await matches({}));
    for (const bad of [{scenario:"other"},{grounding:[]},{property:"other"},{setup_work:"5000000"},
        {recording_report_sha256:doneReport["recording_report_sha256"]},{path_property:"other"},
        ...(operation==="recording_response" ? [{observed_states:1},{cutoff:true},
          {obligations:[{triggered_at:0,responded_at:null},{triggered_at:1,responded_at:1}]},{obligations:[{triggered_at:1,responded_at:0}]}] :
          [{trigger:0},{outcome:{status:"not_yet_triggered"}},{outcome:{status:"unknown"}},{outcome:{status:"discharged",trace:"{}"}}])]) {
      assert(!await matches(bad),JSON.stringify(bad));
    }
  }
}

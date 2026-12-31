import {reductionStatus} from "./tool-reduction.js";
import {relaxationResult} from "./tool-relaxation.js";
// Check identities and completeness at the transport boundary. The engine
// alone establishes whether an execution satisfies the source semantics.
const record = value => value !== null && typeof value === "object" && !Array.isArray(value);
const paid = (work, limit) => typeof work === "string" && /^(0|[1-9][0-9]*)$/.test(work) &&
  BigInt(work) <= BigInt(limit);
const selectionMatches = (selection, expected) =>
  record(selection?.scope) && typeof selection.model === "string" &&
  selection.scenario === expected.scenario && selection.property === expected.property;

function tracePayload(trace) {
  // Serde accepts positional finite envelopes and payloads as well as records.
  const envelope = JSON.parse(trace);
  const raw = Array.isArray(envelope) ? envelope[2] : envelope.payload;
  const payload = Array.isArray(raw) ?
    {source_sha256:raw[0],model:raw[1],scenario:raw[2],property:raw[3],bindings:raw[4],witness:raw[5]} : raw;
  if (Array.isArray(payload.witness)) payload.witness = {initial:payload.witness[0],steps:payload.witness[1]};
  return payload;
}

function replayIdentity(report, payload, sourceHash, traceHash, limit) {
  return report.trace_sha256 === traceHash &&
    payload.source_sha256 === sourceHash && typeof payload.scenario === "string" &&
    typeof payload.property === "string" && selectionMatches(report.selection,payload) &&
    report.selection.model === payload.model && paid(report.work,limit);
}

function sameJson(left, right) {
  if (left === right) return true;
  if (Array.isArray(left)) return Array.isArray(right) && left.length === right.length &&
    left.every((item,index) => sameJson(item,right[index]));
  return record(left) && record(right) && Object.keys(left).length === Object.keys(right).length &&
    Object.keys(left).every(key => Object.hasOwn(right,key) && sameJson(left[key],right[key]));
}

// A presentation completeness check for the default renderer. Semantic
// verification still belongs to strict replay in the worker.
function completeDiagram({mermaid:text, steps:expected, lasso}, steps) {
  if (typeof text !== "string" || text.length > 48 * 1024 ||
      new TextEncoder().encode(text).length > 48 * 1024 ||
      !/^---\ntitle: "[^\n]*"\n---\nsequenceDiagram\n/.test(text) ||
      !/\n    Note over p\d+(?:,p\d+)?: replayed(?: |<br\/>)[^\n]+\n$/.test(text)) return false;
  let count = 0, loop = false, closed = false;
  for (const line of text.split("\n")) {
    if (line.startsWith("    loop ")) {
      if (!lasso || loop || count !== lasso.loop_start ||
          line !== "    loop repeats forever from state " + count) return false;
      loop = true;
    } else if (line === "    end") {
      if (!loop || closed) return false;
      closed = true;
    }
    const message = /^    p\d+->>p\d+: (\d+)\. /.exec(line);
    const stutter = /^    Note over p\d+(?:,p\d+)?: (\d+)\. nothing happens$/.exec(line);
    if (message || stutter) {
      if (closed || (message ?? stutter)[1] !== String(count + 1)) return false;
      if (steps) {
        const step = steps[count];
        const action = Array.isArray(step) ? step[0] : step?.action;
        if (!step || (action === "@stutter") !== !!stutter) return false;
      }
      count++;
    }
  }
  return count === expected && closed === !!lasso;
}

// The receiver binds the exact output to both input hashes and the selected view.
// Keep the potentially large witness and loop comparison in the worker.
function diagramReceiptMatches(report, sourceHash, traceHash, limit, detail = "explained") {
  const {selection,lasso} = report;
  return report.kind === "replay_diagram_v1" && report.source_sha256 === sourceHash &&
    record(selection?.scope) && Array.isArray(selection.bindings) &&
    [selection.model,selection.scenario,selection.property].every(s => typeof s === "string" && s.length) &&
    (lasso === null || (Array.isArray(lasso?.grounding) && Number.isSafeInteger(lasso.trigger) &&
      Number.isSafeInteger(lasso.loop_start) && lasso.trigger >= 0 &&
      lasso.trigger <= lasso.loop_start && lasso.loop_start < report.steps)) &&
    report.trace_sha256 === traceHash && paid(report.work,limit) &&
    Number.isSafeInteger(report.steps) && report.steps >= 0 && report.steps <= 128 &&
    typeof report.mermaid === "string" && report.mermaid.length <= 48 * 1024 &&
    ["explained","full"].includes(detail) &&
    /^    Note over p\d+(?:,p\d+)?: initial(?:<br\/>|$)/m.test(report.mermaid) === (detail === "full");
}

export function diagramMatches(report, trace, sourceHash, traceHash, limit, detail) {
  if (!diagramReceiptMatches(report,sourceHash,traceHash,limit,detail)) return false;
  const payload = tracePayload(trace);
  const steps = payload.witness?.steps;
  return replayIdentity(report,payload,sourceHash,traceHash,limit) &&
    Array.isArray(steps) && report.steps === steps.length &&
    sameJson(report.lasso, payload.lasso ?? null) &&
    completeDiagram(report,steps);
}

export function replayMatches(report, trace, sourceHash, traceHash, limit) {
  if (report.kind !== "replay") return false;
  const payload = tracePayload(trace);
  return replayIdentity(report,payload,sourceHash,traceHash,limit) &&
    Array.isArray(report.witness?.initial) && Array.isArray(report.witness.steps) &&
    report.witness.steps.length === payload.witness?.steps?.length;
}

const outcomes = new Set(["holds","violation","found","unreachable","instance_found","instance_not_found","cutoff"]);
export function ordinarySummary(report,request) {
  const {selection,outcome,stats,engine,coverage,execution} = report;
  const {generation} = request.options;
  const {canonical_keys} = report;
  if (JSON.stringify(canonical_keys) !== JSON.stringify(request.options.symmetry?.keys)) throw Error();
  if (!generationMatches(generation,report,!!canonical_keys) ||
      execution.mode !== request.options.execution || typeof execution.direct_initialization !== "boolean" ||
      !Number.isSafeInteger(execution.direct_actions) || execution.direct_actions < 0 ||
      (execution.mode === "enumerate" && (execution.direct_initialization || execution.direct_actions))) throw Error();
  if (request.operation !== "check" || report.kind !== (request.include_instance ? "check_artifacts_v1" : request.include_trace ? "check_trace_v1" : "check") ||
      typeof selection.model !== "string" || !selection.scope || typeof selection.scope !== "object" ||
      Array.isArray(selection.scope) || request.scenario !== selection.scenario || request.property !== selection.property ||
      !outcomes.has(outcome) || typeof stats.work !== "string" || !/^(0|[1-9][0-9]*)$/.test(stats.work) ||
      BigInt(stats.work) > BigInt(request.options.work_limit)) throw Error();
  return {status:outcome === "cutoff" ? "cutoff" : "checked",selection,outcome,stats,
    work_limit:request.options.work_limit, expectation:report.expectation, generation, engine, coverage, execution,
    ...(canonical_keys ? {canonical_keys} : {})};
}

// A structural counterexample can select a configuration without a trace.
// For a behavioral witness require the same free choices in both envelopes.
async function ordinaryInstanceMatches(report, sourceHash, digest) {
  const {instance_artifact,selection,outcome,trace} = report;
  const selected = ["instance_found","violation","found"].includes(outcome);
  if (instance_artifact === null) return !selected;
  if (!selected) return false;
  const {version,sha256,payload} = JSON.parse(instance_artifact);
  if (!await globalThis.WorkbenchUiReady) return false;
  const ui=await import("./pkg/ui.js");
  if (!ui.valid_configuration_receipt(instance_artifact)) return false;
  const {scope,bindings} = payload.instance;
  return version === 1 && payload.source_sha256 === sourceHash && payload.model === selection.model &&
    payload.origin_scenario === selection.scenario && sameJson(scope,selection.scope) &&
    Array.isArray(bindings) && Array.isArray(selection.bindings) &&
    selection.bindings.every(fixed=>bindings.some(actual=>sameJson(fixed,actual))) &&
    (trace == null || sameJson(tracePayload(trace).bindings,bindings)) &&
    JSON.stringify({version,sha256,payload}) === instance_artifact &&
    await digest(JSON.stringify(payload)) === sha256;
}

export async function ordinaryTraceMatches(report, sourceHash, digest) {
  const {trace,selection,outcome} = report;
  if (trace === null) return outcome !== "found" && !(outcome === "violation" && report.stats.states !== "0");
  if (typeof trace !== "string" || !["found","violation"].includes(outcome)) return false;
  const {version,payload,sha256} = JSON.parse(trace);
  return (version === 1 ? !Object.hasOwn(payload,"lasso") : version === 2 && record(payload.lasso)) &&
    payload.source_sha256 === sourceHash && payload.model === selection.model &&
    payload.scenario === selection.scenario && payload.property === selection.property &&
    Array.isArray(payload.bindings) && Array.isArray(selection.bindings) &&
    selection.bindings.every(b=>payload.bindings.some(actual=>sameJson(actual,b))) &&
    Array.isArray(payload.witness?.initial) && Array.isArray(payload.witness.steps) &&
    JSON.stringify({version,sha256,payload}) === trace && await digest(JSON.stringify(payload)) === sha256;
}

// First-party exercises use the engine's named trace format. Ordinary
// replay also accepts positional artifacts, which need Rust normalization.
export function lessonWitnessMatches(trace, check, replay) {
  const payload = JSON.parse(trace).payload;
  return record(payload?.witness) && sameJson(payload.witness,check.evidence.witness) &&
    sameJson(payload.lasso ?? null,check.evidence.lasso ?? null) &&
    sameJson(payload.lasso ?? null,replay.lasso ?? null) &&
    sameJson(payload.witness,replay.witness) && Array.isArray(payload.bindings) &&
    sameJson(payload.bindings,check.instance?.bindings) &&
    sameJson(payload.bindings,replay.instance?.bindings) &&
    Array.isArray(check.selection.bindings) && sameJson(check.selection.bindings,replay.selection.bindings);
}

function replayMatchesSide(replay, report, scenario) {
  if (!record(replay) || replay.status !== "verified" || !paid(replay.work,report.work) ||
      !Number.isSafeInteger(replay.calls) || replay.calls < 0) return false;
  if (replay.trace_omitted === true) return replay.trace === null;
  if (replay.trace_omitted !== false || typeof replay.trace !== "string") return false;
  try {
    const payload = tracePayload(replay.trace);
    return payload.source_sha256 === report.source_sha256 && payload.scenario === scenario &&
      payload.property === report.property && sameJson(payload.lasso ?? null,replay.lasso) &&
      Array.isArray(payload.witness.steps) && payload.witness.steps.length === replay.calls;
  } catch { return false; }
}

function sideMatches(side, scenario, report, supplied) {
  if (!record(side)) return false;
  const {search_status:status, result, replay} = side;
  if (side.scenario !== scenario) return false;
  if (supplied !== undefined) {
    return side.origin === "supplied" && status === "not_applicable" && result === null &&
      side.diagnostic === null && (replay === null ? report.status !== "complete" :
        replayMatchesSide(replay,report,scenario) && replay.trace === supplied);
  }
  if (side.origin !== "search" ||
      (report.status === "complete" && status !== "complete")) return false;
  if (!result) return result === null && replay === null &&
    (status === "unstarted" || (["error","cutoff"].includes(status) && record(side.diagnostic)));
  if (!selectionMatches(result.selection,{scenario,property:report.property}) ||
      !paid(result.stats?.work,report.work)) return false;
  if (status === "cutoff") return result.outcome === "cutoff" && replay === null;
  if (status !== "complete" || !["holds","violation"].includes(result.outcome)) return false;
  if (result.outcome === "holds") return replay === null;
  // A budget can expire after discovery but before strict replay.
  if (replay === null) return report.status !== "complete";
  return replayMatchesSide(replay,report,scenario);
}

// The finite trace reader also accepts positional records. Use the typed
// replay's field order for those records, never object insertion order.
function traceValueMatches(raw, typed) {
  if (Array.isArray(raw) && record(typed)) {
    const fields = "sort" in typed ? ["sort","name"] : "kind" in typed ? ["kind","value"] : ["name","value"];
    return raw.length === fields.length && fields.every((key,i) =>
      Object.hasOwn(typed,key) && traceValueMatches(raw[i],typed[key]));
  }
  if (Array.isArray(raw)) return Array.isArray(typed) && raw.length === typed.length &&
    raw.every((value,i) => traceValueMatches(value,typed[i]));
  if (record(raw)) return record(typed) && Object.keys(raw).length === Object.keys(typed).length &&
    Object.keys(raw).every(key => Object.hasOwn(typed,key) && traceValueMatches(raw[key],typed[key]));
  return raw === typed;
}

function selectedTraceMatches(selected, replay) {
  if (replay.trace_omitted) return true;
  const {initial,steps} = tracePayload(replay.trace).witness;
  const step = steps[selected.state-1];
  const [action,args,destination] = Array.isArray(step) ? step :
    [step?.action,step?.arguments,step?.destination];
  return (selected.baseline_omitted || traceValueMatches(selected.state ? destination : initial,selected.baseline)) &&
    (!selected.state || selected.incoming_call_omitted ||
      (action === selected.incoming_call.action && traceValueMatches(args,selected.incoming_call.arguments)));
}

export function fairnessInspectionMatches(request, report, sourceHash) {
  if (report?.kind !== "fairness_assumptions_v1" || report.source_sha256 !== sourceHash ||
      report.scenario !== request.scenario || report.property !== request.property ||
      report.work_limit !== request.work_limit) return false;
  const {instance,work,groups,obligations} = report.assumptions;
  if (!paid(work,request.work_limit) || !record(instance) ||
      !Array.isArray(groups) || !Array.isArray(obligations)) return false;
  if (request.instance !== undefined) {
    const pin = JSON.parse(request.instance).payload;
    if (pin.source_sha256 !== sourceHash || !sameJson(pin.instance,instance)) return false;
  }
  // Distinct obligations are numbered in order of first occurrence.
  // A group may be empty or point to the same obligation more than once.
  const size = new TextEncoder().encode(request.source).length;
  let next = 0;
  for (const group of groups) {
    if (!["weak","strong"].includes(group.strength) ||
        !paid(group.span?.start,size) || !paid(group.span?.end,size) ||
        Number(group.span.start) >= Number(group.span.end) ||
        !Array.isArray(group.obligation_indices)) return false;
    for (const index of group.obligation_indices) {
      if (!Number.isSafeInteger(index) || index < 0 || index > next ||
          obligations[index]?.strength !== group.strength) return false;
      if (index === next) next++;
    }
  }
  return next === obligations.length;
}

function contrastSelectionMatches(request, report, sourceHash) {
  if (request.instance !== undefined) {
    const pin = JSON.parse(request.instance).payload;
    if (request.mode !== "fairness" || pin.source_sha256 !== sourceHash ||
        !sameJson(pin.instance,report.instance)) return false;
    for (const side of [report.baseline,report.alternative]) {
      // Selection bindings describe scenario declarations, which may be
      // partial. The assumption inspection carries the complete assignment.
      if (side.assumptions === null ? report.status === "complete" :
          !sameJson(side.assumptions.instance,pin.instance)) return false;
      if (side.result && !sameJson(side.result.selection.scope,pin.instance.scope)) return false;
      if (side.replay?.trace) {
        const payload = tracePayload(side.replay.trace);
        if (!sameJson(payload.bindings,pin.instance.bindings)) return false;
      }
    }
  } else if (report.instance !== null) return false;
  const selected = report.selected_state;
  if (request.state === undefined) return selected === null;
  if (selected?.state !== request.state || ![true,false,null].includes(selected.alternative_reached) ||
      typeof selected.baseline_omitted !== "boolean" || typeof selected.incoming_call_omitted !== "boolean" ||
      (selected.alternative_reached !== true && selected.difference !== null)) return false;
  const replay = report.baseline.replay;
  if (!replay || request.state > replay.calls) {
    return selected.baseline === null && selected.incoming_call === null &&
      !selected.baseline_omitted && !selected.incoming_call_omitted && selected.alternative_reached === null;
  }
  if (selected.baseline_omitted ? selected.baseline !== null : !Array.isArray(selected.baseline)) return false;
  if (selected.difference !== null && selected.difference.state !== request.state) return false;
  const path = report.assessment?.path;
  if (selected.difference !== null && (!Number.isSafeInteger(path?.first_different_state) ||
      path.first_different_state < 0 || path.first_different_state > request.state)) return false;
  if (path?.first_different_state === request.state && !sameJson(path.first_difference,selected.difference)) return false;
  const reached = selected.alternative_reached;
  if (path === undefined) {
    // The allowance can end after strict replay but before comparison starts.
    if (reached !== null) return false;
  } else {
    if (!Number.isSafeInteger(path.completed_steps) || path.completed_steps < 0 ||
        path.completed_steps > replay.calls) return false;
    switch (path.status) {
      case "blocked":
        if (path.blocked_step.call !== path.completed_steps+1 ||
            reached !== (request.state < path.blocked_step.call)) return false;
        break;
      case "completed":
        if (path.completed_steps !== replay.calls || reached !== true) return false;
        break;
      case "initial_rejected":
        if (reached !== false) return false;
        break;
      case "unfinished":
        if (reached === false || (reached === true && request.state > path.completed_steps)) return false;
        break;
      default: return false;
    }
  }
  if (!selectedTraceMatches(selected,replay)) return false;
  if (!request.state) return !selected.incoming_call_omitted && selected.incoming_call === null;
  return selected.incoming_call_omitted ? selected.incoming_call === null :
    typeof selected.incoming_call?.action === "string" && Array.isArray(selected.incoming_call.arguments);
}

function blockedCallMatches(report) {
  const {status,disposition,path} = report.assessment;
  const blocked = path?.blocked_step;
  if (path?.status !== "blocked") return blocked == null && disposition !== "blocked";
  const replay = report.baseline.replay;
  const index = path.completed_steps;
  const property = report.assessment.property;
  const failure = property.first_false_state;
  if (replay.lasso == null) {
    if (!Object.hasOwn(property,"first_false_state") || Object.hasOwn(property,"trigger")) return false;
  } else if (Object.hasOwn(property,"first_false_state") ||
      !Number.isSafeInteger(replay.lasso.trigger) || property.trigger !== replay.lasso.trigger ||
      !sameJson(property.grounding,replay.lasso.grounding)) return false;
  if (report.mode !== "behavior" || status !== "complete" ||
      (failure != null && (!Number.isSafeInteger(failure) || failure < 0 || failure > index)) ||
      disposition !== (failure == null ? "blocked" : "survives") ||
      !Number.isSafeInteger(index) || index < 0 || index >= replay.calls ||
      blocked.source_state !== index || blocked.call !== index+1 ||
      typeof blocked.action !== "string" || !Array.isArray(blocked.arguments)) return false;
  if (replay.trace_omitted) return true;
  const step = tracePayload(replay.trace).witness.steps[index];
  const [action,args] = Array.isArray(step) ? step : [step.action,step.arguments];
  return action === blocked.action && traceValueMatches(args,blocked.arguments);
}

export function contrastMatches(request, report, sourceHash, session) {
  if (report.kind !== "contrast" || report.source_sha256 !== sourceHash ||
      report.mode !== request.mode || report.property !== request.property ||
      report.work_limit !== request.work_limit || !paid(report.work,request.work_limit) ||
      !["complete","cutoff","error"].includes(report.status) ||
      !sideMatches(report.baseline,request.baseline,report,request.baseline_trace) ||
      !sideMatches(report.alternative,request.alternative,report)) return false;
  try {
    if (!blockedCallMatches(report) || !contrastSelectionMatches(request,report,sourceHash) ||
        !sameJson(request.observables,report.observables)) return false;
    if (request.observables !== undefined) {
      const calls = report.baseline.replay?.calls;
      if (request.mode !== "behavior" ||
          (calls !== undefined && (!Number.isSafeInteger(calls) || calls < 0 || calls > 4294967295)) ||
          !session.matches_observations(JSON.stringify(request.observables),
            JSON.stringify(report.assessment),calls)) return false;
    } else if (report.assessment?.observations !== undefined) return false;
  } catch { return false; }
  if (!record(report.assessment)) return false;
  const {status,disposition,path} = report.assessment;
  if (report.status === "complete" && disposition === "survives" &&
      report.alternative.result?.outcome === "holds") return false;
  if (status === "not_applicable") return disposition === "no_baseline_violation" &&
    report.baseline.result?.outcome === "holds";
  if (status !== "complete") return report.status !== "complete" &&
    ["unstarted","cutoff","error"].includes(status) && disposition === null;
  return report.baseline.replay?.status === "verified" && record(path) &&
    ["initial_rejected","blocked","loop_open","trigger_absent","response_seen",
      "excluded_by_fairness","survives","no_violation_on_path"].includes(disposition);
}

export function continuationMatches(request, report, traceHash, sourceHash) {
  if (report.trace_sha256 !== traceHash || report.through !== request.through ||
      !paid(report.work,request.work_limit)) return false;
  const command = request.command;
  if (command.kind === "choices") {
    const {choices, completeness} = report;
    if (report.kind !== "continuation_choices" || !Array.isArray(choices) ||
        choices.length > command.limit ||
        !choices.every(step => typeof step?.action === "string" &&
          Array.isArray(step.arguments) && Array.isArray(step.destination))) return false;
    // After every named edge the engine offers one implicit stutter, even at deadlock.
    const idle = choices.findIndex(step => step.action === "@stutter");
    switch (completeness) {
      case "complete": return idle >= 0 && idle === choices.length - 1 && !choices[idle].arguments.length;
      case "truncated": return idle === -1 && choices.length === command.limit;
      case "cutoff": return choices.length === 0;
      default: return false;
    }
  }
  if (command.kind !== "check" || report.kind !== "continuation_check" ||
      !sameJson(command.selected,report.selected)) return false;
  if (report.outcome !== "fair_failure") {
    return ["disabled","not_yet_triggered","discharged","no_fair_failure","cutoff"].includes(report.outcome) &&
      report.failure_trace === null;
  }
  if (typeof report.failure_trace !== "string") return false;
  try {
    const original = JSON.parse(request.trace).payload;
    const payload = JSON.parse(report.failure_trace).payload;
    const prefix = steps => steps.slice(0,request.through);
    return payload.source_sha256 === sourceHash && payload.scenario === request.scenario &&
      payload.property === request.property && payload.model === original.model &&
      sameJson(payload.bindings,original.bindings) &&
      sameJson(payload.witness.initial,original.witness.initial) &&
      payload.lasso.trigger === original.lasso.trigger &&
      sameJson(payload.lasso.grounding,original.lasso.grounding) &&
      sameJson(prefix(payload.witness.steps),prefix(original.witness.steps)) &&
      sameJson(payload.witness.steps[request.through],command.selected);
  } catch { return false; }
}

// Recompute the v1 identity of a successfully resolved graph. Only reachable
// sources participate. Their ASCII IDs make JS and Rust sibling ordering agree.
export async function bundleMatches(entry, manifest, report, digest) {
  if (report?.kind !== "resolved_bundle" || typeof report.source !== "string" ||
      manifest?.schema !== "model-workbench/source-bundle/v1" ||
      !Array.isArray(manifest.sources) || manifest.sources.length > 32) return false;
  const parts = new Map(manifest.sources.map(part=>[part.id,part]));
  if (parts.size !== manifest.sources.length) return false;
  const active = new Set(), done = new Set(), identity = [];
  async function visit(id) {
    if (done.has(id)) return true;
    const part = parts.get(id);
    if (!part || active.has(id) || !Array.isArray(part.requires) || typeof part.source !== "string") return false;
    active.add(id);
    const dependencies = [...part.requires].sort();
    for (const dep of dependencies) if (!await visit(dep)) return false;
    identity.push([id,dependencies,await digest(part.source)]);
    active.delete(id);
    done.add(id);
    return true;
  }
  if (!await visit(entry)) return false;
  const key = await digest(JSON.stringify([entry,identity]));
  return report.source.startsWith("// model-workbench bundle v1 "+key+"\n");
}

// A matched path identifies one possible execution. Checking the original
// application observations and mapping remains a separate operation.
export async function recordingMatches(request, report, sourceHash, reportHash, digest, model) {
  try {
    const saved = JSON.parse(request.recording_report);
    const path = saved.result.path;
    if (saved.source_sha256 !== sourceHash || saved.completion !== "complete" ||
        saved.result.status !== "matched" || !Array.isArray(path.steps) ||
        report.kind !== request.operation || report.source_sha256 !== sourceHash ||
        report.recording_report_sha256 !== reportHash || report.scenario !== saved.scenario ||
        report.path_property !== saved.property || report.property !== request.property) return false;
    const finite = request.operation === "recording_response";
    const work = finite ? [report.setup_work,report.replay_work,report.observation_work]
      : [report.setup_work,report.continuation_work];
    if (!work.every(n=>paid(n,request.work_limit)) ||
        work.reduce((sum,n)=>sum+BigInt(n),0n) > BigInt(request.work_limit)) return false;
    if (!sameJson(report.grounding,request.grounding) &&
        !(finite && report.cutoff && report.grounding === null && report.observed_states === 0)) return false;
    if (finite) {
      const {observed_states:count, obligations, cutoff} = report;
      return typeof cutoff === "boolean" && Number.isInteger(count) && count >= 0 &&
        (cutoff ? count < path.steps.length+1 : count === path.steps.length+1) &&
        Array.isArray(obligations) && obligations.every(({triggered_at:t,responded_at:r},i) =>
          Number.isInteger(t) && t >= 0 && t < count && (!i || t > obligations[i-1].triggered_at) &&
          (r === null || (Number.isInteger(r) && r >= t && r < count)) &&
          // One response discharges all outstanding triggers for this binding.
          (!i || (obligations[i-1].responded_at ?? Infinity) < t ||
            obligations[i-1].responded_at === r));
    }
    if (request.operation !== "recording_continuation" || report.trigger !== request.trigger) return false;
    const {status,trace} = report.outcome;
    if (status !== "cutoff" && (status === "not_yet_triggered") !== (request.trigger > path.steps.length)) return false;
    if (status !== "fair_failure") {
      return ["not_yet_triggered","discharged","no_fair_failure","cutoff"].includes(status) &&
        !Object.hasOwn(report.outcome,"trace");
    }
    // The engine emits canonical compact temporal envelopes. Bind the entire
    // suffix, including loop closure. Semantic replay remains an explicit tool.
    const envelope = JSON.parse(trace);
    const {payload,version,sha256} = envelope;
    if (version !== 2 || typeof model !== "string" || payload.model !== model ||
        trace !== JSON.stringify({version,sha256,payload}) ||
        sha256 !== await digest(JSON.stringify(payload))) return false;
    const {witness,lasso} = payload;
    if (!Array.isArray(witness.steps) || !witness.steps.every(step =>
      typeof step?.action === "string" && Array.isArray(step.arguments) &&
      Array.isArray(step.destination))) return false;
    const loop = lasso.loop_start === 0 ? witness.initial : witness.steps[lasso.loop_start-1].destination;
    if (!sameJson(loop,witness.steps.at(-1).destination)) return false;
    return payload.source_sha256 === sourceHash && payload.scenario === saved.scenario &&
      payload.property === request.property && sameJson(payload.bindings,saved.instance.bindings) &&
      sameJson(witness.initial,path.initial) && sameJson(witness.steps.slice(0,path.steps.length),path.steps) &&
      lasso.trigger === request.trigger && sameJson(lasso.grounding,request.grounding) &&
      Number.isInteger(lasso.loop_start) && lasso.loop_start >= path.steps.length &&
      lasso.loop_start < witness.steps.length;
  } catch { return false; }
}

export function generationMatches(requested, {engine,coverage,outcome,stats}, canonical = false) {
  if (!["generic","structured"].includes(engine)) return false;
  // Planning can use the entire allowance before either certification.
  const planningCutoff = outcome === "cutoff" &&
    ["candidates_started","admissible_instances","states","named_edges","transition_work"]
      .every(key => stats?.[key] === "0");
  if (canonical) {
    if (requested === "projected") return false;
    if (coverage === "labeled") return planningCutoff && engine === "generic";
    if (coverage !== "representatives") return false;
  } else if (coverage !== "labeled" && !(requested === "projected" && coverage === "projected")) {
    return false;
  }
  if (["auto","projected"].includes(requested) || engine === requested) return true;
  return requested === "structured" && engine === "generic" && !canonical && planningCutoff;
}

// Verify the final Worker hop before exposing a replacement artifact.
// The digest detects transport drift. The engine performs strict replay.
export function shorteningResult(packet, request, local = false) {
  return receiptResult(packet,{...request,operation:"shorten_loop"},local);
}

// Internal envelope, two artifact digests and the presentation digest
// add up to 261 bytes. The exported answer retains its own 64 KiB cap.
export const ordinaryPacketLimit = 65536 + 320;

// The worker and its caller must agree on which successful replies carry
// the original response bytes instead of a summarized tool result.
export function usesReceipt({operation,include_trace,include_instance}) {
  if (operation === "check") return include_trace === true || include_instance === true;
  return ["invariant_coverage","pending_coverage","replay_diagram","shorten_loop","compare_fairness","relax_fairness","inspect_reduction",
    "check_reduced_safety","check_recording"].includes(operation);
}

export async function receiptResult(packet, request, local = false) {
  const encoder = new TextEncoder();
  const digest = async text => Array.from(new Uint8Array(
    await crypto.subtle.digest("SHA-256",encoder.encode(text))),
    b => b.toString(16).padStart(2,"0")).join("");
  if (!packet?.raw) {
    if (packet?.status === "diagnostic" && typeof packet.message === "string" &&
        packet.source_sha256 === await digest(request.source))
      return {status:"diagnostic",kind:packet.kind,message:packet.message,span:packet.span,
        truncated:packet.truncated,source_sha256:packet.source_sha256};
    if (packet?.status === "output_limit") return {status:"output_limit"};
    throw Error();
  }
  const {raw,presentation_sha256} = packet;
  if (typeof raw !== "string" || raw.length > (local ? 67108864 : request.operation === "check" ? ordinaryPacketLimit - 64 : 65536) ||
      presentation_sha256 !== await digest(raw)) throw Error();
  const reply = JSON.parse(raw);
  const {ok,report} = reply;
  if (request.operation === "check" && usesReceipt(request)) {
    const source_sha256 = await digest(request.source);
    if (ok !== true || encoder.encode(raw).length + 64 > ordinaryPacketLimit ||
        report.source_sha256 !== source_sha256 || report.work_limit !== request.options.work_limit ||
        report.generation !== request.options.generation) throw Error();
    const result = {...ordinarySummary(report,request),source_sha256};
    for (const [flag,key,hash] of [["include_trace","trace","trace_sha256"],
        ["include_instance","instance_artifact","instance_sha256"]]) {
      if (!request[flag]) {
        if (Object.hasOwn(report,key) || Object.hasOwn(report,hash)) throw Error();
        continue;
      }
      const value = report[key];
      if (value !== null && typeof value !== "string" ||
          report[hash] !== (value === null ? null : await digest(value))) throw Error();
      result[key] = value;
    }
    if (request.include_trace && !await ordinaryTraceMatches(report,source_sha256,digest)) throw Error();
    if (request.include_instance && !await ordinaryInstanceMatches(report,source_sha256,digest)) throw Error();
    return encoder.encode(JSON.stringify(result)).length <= 65536 ? result : {status:"output_limit"};
  }
  if (["invariant_coverage","pending_coverage"].includes(request.operation)) {
    // The Worker checks the full typed table against WASM. Bind those same
    // bytes to this call before deriving a status for the page or tool.
    const source_sha256 = await digest(request.source);
    if (ok !== true || !sameJson(Object.keys(reply).sort(),["ok","report"]) ||
        encoder.encode(raw).length + 64 > 65536 ||
        report.kind !== request.operation+"_v1" || report.source_sha256 !== source_sha256 ||
        report.scenario !== request.scenario || report.property !== request.property ||
        report.work_limit !== request.work_limit || !paid(report.work,request.work_limit) ||
        !["holds","violation","cutoff"].includes(report.verdict) ||
        !paid(report.states,"18446744073709551615") ||
        report.states !== "0" && report.work === "0" ||
        report.states === "0" && report.verdict === "violation") throw Error();
    const complete = report.verdict === "holds" && report.states !== "0";
    if (request.operation === "pending_coverage") {
      if (!Array.isArray(report.rows) || typeof report.exhaustive !== "boolean" ||
          report.exhaustive && !complete ||
          report.states === "0" && report.verdict !== "cutoff") throw Error();
    } else if (!Array.isArray(report.actions?.rows) ||
        !["observed","unsupported"].includes(report.branches?.status) ||
        !complete && (report.actions.exhaustive || report.branches.exhaustive)) throw Error();
    const result = {status:report.verdict === "cutoff" ? "cutoff" : "checked",report,source_sha256};
    return encoder.encode(JSON.stringify(result)).length <= 65536 ? result : {status:"output_limit"};
  }
  if (request.operation === "replay_diagram") {
    const source_sha256 = await digest(request.source);
    if (ok !== true || !sameJson(Object.keys(reply).sort(),["ok","report"]) ||
        encoder.encode(raw).length + 64 > 65536 ||
        !diagramReceiptMatches(report,source_sha256,await digest(request.trace),
          request.work_limit,request.detail) || !completeDiagram(report)) throw Error();
    const result = {status:"replayed_diagram",report,source_sha256};
    return encoder.encode(JSON.stringify(result)).length <= 65536 ? result : {status:"output_limit"};
  }
  if (request.operation === "check_recording") {
    const source_sha256 = await digest(request.source);
    const schema = request.mapping_kind === "operation"
      ? "model-workbench/operation-recording-check/v1" : "model-workbench/recording-check/v1";
    // The engine checked the full report before issuing the receipt.
    if (ok !== true || encoder.encode(raw).length + 64 > 65536 ||
        report.schema !== schema || report.source_sha256 !== source_sha256 ||
        report.scenario !== request.scenario || report.work_limit !== request.work_limit ||
        !paid(report.work, request.work_limit) ||
        report.mapping_sha256 !== await digest(request.mapping) ||
        report.recording_sha256 !== await digest(request.recording) ||
        !["matched","mismatch","unresolved"].includes(report.result.status)) throw Error();
    const result = {status:report.result.status,report,source_sha256};
    return encoder.encode(JSON.stringify(result)).length<=65536 ? result : {status:"output_limit"};
  }
  if (request.operation === "check_reduced_safety") {
    if (!sameJson(Object.keys(reply).sort(),["ok","report"]) || ok!==true ||
        encoder.encode(raw).length+64>65536) throw Error();
    const source_sha256 = await digest(request.source);
    const expected={...request.request,trace_requested:true};
    if (expected.classes.length) expected.binding_strategy="membership";
    const check=report.report.check;
    if (report.report.source_sha256!==source_sha256 || !sameJson(expected,report.report.request) ||
        check.status!=="checked") throw Error();
    // The application already loads this module. Reuse its protocol reader
    // without mounting another UI or copying the evaluator into this realm.
    if (!await globalThis.WorkbenchUiReady) throw Error();
    const ui=await import("./pkg/ui.js");
    if (!ui.valid_reduced_receipt(raw)) throw Error();
    const status=check.result.verdict.kind;
    const result = {status,report,source_sha256};
    return encoder.encode(JSON.stringify(result)).length<=65536 ? result : {status:"output_limit"};
  }
  if (request.operation === "inspect_reduction") {
    const {source_sha256} = report;
    if (!sameJson(Object.keys(reply).sort(),["ok","report"]) || ok!==true ||
        encoder.encode(raw).length+64>65536 || source_sha256!==await digest(request.source) ||
        !sameJson(request.request,report.request)) throw Error();
    const status = reductionStatus(report,paid);
    const result = {status,report,source_sha256};
    return encoder.encode(JSON.stringify(result)).length<=65536 ? result : {status:"output_limit"};
  }
  if (request.operation === "relax_fairness") {
    if (Object.hasOwn(reply,"error")) throw Error();
    if (ok !== true || encoder.encode(raw).length + 64 > 65536) throw Error();
    return relaxationResult(report, request, digest, sameJson);
  }
  if (request.operation === "compare_fairness") {
    const {schema,source_sha256,request:input,rows,summary} = report.comparison;
    const ranked = request.coordinates !== undefined;
    const samePoint = (point,i) => JSON.stringify(point) === JSON.stringify(request.coordinates?.[i]);
    const pin = request.instance === undefined ? null : await digest(request.instance);
    if (ok !== true || report.kind !== "fairness_comparison_v1" ||
        schema !== "model-workbench/fairness/v1" || source_sha256 !== await digest(request.source) ||
        report.pin_sha256 !== pin || input.instance_requested !== (pin !== null) ||
        input.mode !== (ranked ? "settings" : "scenarios") ||
        input.order !== (ranked ? "caller_coordinates" : null) ||
        input.universe !== (ranked ? "listed" : null) || input.property !== request.property ||
        input.reuse_graph !== (request.reuse_graph ?? true) || input.work_limit !== request.work_limit ||
        rows.length !== request.scenarios.length || input.scenarios.length !== rows.length ||
        !request.scenarios.every((name,i)=>input.scenarios[i].scenario === name &&
          samePoint(input.scenarios[i].coordinates,i) && samePoint(rows[i].setting?.coordinates,i) &&
          input.scenarios[i].ordinal === i && rows[i].scenario === name && rows[i].ordinal === i) ||
        ![summary.comparison,summary.evidence].every(value=>["complete","partial"].includes(value))) throw Error();
    const status = summary.comparison === "complete" && summary.evidence === "complete" ? "compared" : "incomplete";
    const result = {status,report,source_sha256};
    return encoder.encode(JSON.stringify(result)).length <= 65536 ? result : {status:"output_limit"};
  }
  if (ok !== true || report.kind !== "loop_shortening_v1" ||
      report.trace_sha256 !== await digest(request.trace) ||
      report.source_sha256 !== await digest(request.source) ||
      report.work_limit !== request.work_limit || !paid(report.work,request.work_limit)) throw Error();
  const {status} = report.outcome;
  if (!["cutoff","unchanged","shortened"].includes(status) ||
      (status === "shortened") !== (typeof report.outcome.trace === "string")) throw Error();
  const result = {status,report,source_sha256:report.source_sha256};
  return local || encoder.encode(JSON.stringify(result)).length <= 65536 ? result : {status:"output_limit"};
}

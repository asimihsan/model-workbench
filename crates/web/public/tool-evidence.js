// Check identities and completeness at the transport boundary. The engine
// alone establishes whether an execution satisfies the source semantics.
const record = value => value !== null && typeof value === "object" && !Array.isArray(value);
const paid = (work, limit) => typeof work === "string" && /^(0|[1-9][0-9]*)$/.test(work) &&
  BigInt(work) <= BigInt(limit);
const selectionMatches = (selection, expected) =>
  record(selection?.scope) && typeof selection.model === "string" &&
  selection.scenario === expected.scenario && selection.property === expected.property;

function replayIdentity(report, trace, sourceHash, traceHash, limit) {
  // Serde accepts positional finite envelopes and payloads as well as records.
  const envelope = JSON.parse(trace);
  const raw = Array.isArray(envelope) ? envelope[2] : envelope.payload;
  const payload = Array.isArray(raw) ?
    {source_sha256:raw[0],model:raw[1],scenario:raw[2],property:raw[3]} : raw;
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
function completeDiagram(text, steps, lasso) {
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
      const step = steps[count];
      const action = Array.isArray(step) ? step[0] : step?.action;
      if (closed || !step || (action === "@stutter") !== !!stutter ||
          (message ?? stutter)[1] !== String(count + 1)) return false;
      count++;
    }
  }
  return count === steps.length && closed === !!lasso;
}

export function diagramMatches(report, trace, sourceHash, traceHash, limit) {
  if (report.kind !== "replay_diagram_v1" || report.source_sha256 !== sourceHash ||
      !replayIdentity(report,trace,sourceHash,traceHash,limit)) return false;
  const envelope = JSON.parse(trace);
  const payload = Array.isArray(envelope) ? envelope[2] : envelope.payload;
  const witness = Array.isArray(payload) ? payload[5] : payload.witness;
  const steps = Array.isArray(witness) ? witness[1] : witness?.steps;
  return Array.isArray(steps) && report.steps === steps.length && report.steps <= 128 &&
    sameJson(report.lasso, payload.lasso ?? null) &&
    completeDiagram(report.mermaid,steps,report.lasso);
}

export function replayMatches(report, trace, sourceHash, traceHash, limit) {
  return report.kind === "replay" && replayIdentity(report,trace,sourceHash,traceHash,limit) &&
    Array.isArray(report.witness?.initial) && Array.isArray(report.witness.steps);
}

function sideMatches(side, scenario, report) {
  if (!record(side)) return false;
  const {search_status:status, result, replay} = side;
  if (side.scenario !== scenario || side.origin !== "search" ||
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
  return replay.status === "verified" && paid(replay.work,report.work) &&
    Number.isSafeInteger(replay.calls) && replay.calls >= 0 &&
    (replay.trace_omitted === true ? replay.trace === null :
      replay.trace_omitted === false && typeof replay.trace === "string");
}

export function contrastMatches(request, report, sourceHash) {
  if (report.kind !== "contrast" || report.source_sha256 !== sourceHash ||
      report.mode !== request.mode || report.property !== request.property ||
      report.work_limit !== request.work_limit || !paid(report.work,request.work_limit) ||
      !["complete","cutoff","error"].includes(report.status) ||
      !sideMatches(report.baseline,request.baseline,report) ||
      !sideMatches(report.alternative,request.alternative,report)) return false;
  if (!record(report.assessment)) return false;
  const {status,disposition,path} = report.assessment;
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

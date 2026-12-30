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

export function diagramMatches(report, trace, sourceHash, traceHash, limit) {
  if (report.kind !== "replay_diagram_v1" || report.source_sha256 !== sourceHash ||
      !replayIdentity(report,trace,sourceHash,traceHash,limit)) return false;
  const envelope = JSON.parse(trace);
  const payload = Array.isArray(envelope) ? envelope[2] : envelope.payload;
  const witness = Array.isArray(payload) ? payload[5] : payload.witness;
  const steps = Array.isArray(witness) ? witness[1] : witness?.steps;
  return Array.isArray(steps) && report.steps === steps.length && report.steps <= 128 &&
    (payload.lasso === undefined ? report.lasso === null :
      record(report.lasso) && report.lasso.trigger === payload.lasso.trigger &&
      report.lasso.loop_start === payload.lasso.loop_start) &&
    typeof report.mermaid === "string" && /^---\ntitle: "[^\n]*"\n---\nsequenceDiagram\n/.test(report.mermaid) &&
    new TextEncoder().encode(report.mermaid).length <= 48 * 1024;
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

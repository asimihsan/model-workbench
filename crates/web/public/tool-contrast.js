import {paid, record, sameJson, selectionMatches, tracePayload} from "./tool-evidence-checks.js";

/** @typedef {import("./contrast-request.mjs").ContrastRequest} ContrastRequest */
/** @typedef {Extract<import("./contrast-reply.mjs").ContrastReply, {ok: true}>["report"]} ContrastReport */
/** @typedef {ContrastReport["baseline"] | ContrastReport["alternative"]} Side */
/** @typedef {NonNullable<Side["replay"]>} Replay */
/** @typedef {NonNullable<ContrastReport["selected_state"]>} SelectedState */
/** @typedef {{matches_observations(observables: string, assessment: string, calls?: number): boolean}} ObservationVerifier */

/** @param {Replay | null} replay @param {ContrastReport} report @param {string} scenario */
function replayMatchesSide(replay, report, scenario) {
  if (!record(replay) || replay.status !== "verified" || !paid(replay.work,report.work) ||
      !Number.isSafeInteger(replay.calls) || replay.calls < 0) return false;
  if (replay.trace_omitted === true) return replay.trace === null;
  if (replay.trace_omitted !== false || typeof replay.trace !== "string") return false;
  try {
    const payload = tracePayload(replay.trace);
    return payload.source_sha256 === report.source_sha256 && payload.scenario === scenario &&
      payload.property === report.property && sameJson(payload.lasso ?? null,replay.lasso) &&
      record(payload.witness) && Array.isArray(payload.witness.steps) && payload.witness.steps.length === replay.calls;
  } catch { return false; }
}

/** @param {Side} side @param {string} scenario @param {ContrastReport} report @param {string | null} [supplied] */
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
/** @param {unknown} raw @param {unknown} typed @returns {boolean} */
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

/** @param {SelectedState} selected @param {Replay} replay */
function selectedTraceMatches(selected, replay) {
  if (replay.trace_omitted) return true;
  if (typeof replay.trace !== "string") return false;
  const witness = tracePayload(replay.trace).witness;
  if (!record(witness) || !Array.isArray(witness.steps)) return false;
  const {initial,steps} = witness;
  /** @type {unknown} */
  const step = steps[selected.state-1];
  const [action,args,destination] = Array.isArray(step) ? step : record(step) ?
    [step.action,step.arguments,step.destination] : [];
  return (selected.baseline_omitted || traceValueMatches(selected.state ? destination : initial,selected.baseline)) &&
    (!selected.state || selected.incoming_call_omitted ||
      (selected.incoming_call !== null && action === selected.incoming_call.action &&
        traceValueMatches(args,selected.incoming_call.arguments)));
}

/** @param {ContrastRequest} request @param {ContrastReport} report @param {string} sourceHash */
function contrastSelectionMatches(request, report, sourceHash) {
  if (request.instance !== undefined) {
    if (request.mode !== "fairness" || typeof request.instance !== "string") return false;
    /** @type {unknown} */
    const envelope = JSON.parse(request.instance);
    if (!record(envelope) || !record(envelope.payload) || !record(envelope.payload.instance)) return false;
    const {instance} = envelope.payload;
    if (envelope.payload.source_sha256 !== sourceHash || !sameJson(instance,report.instance)) return false;
    for (const side of [report.baseline,report.alternative]) {
      // Selection bindings describe scenario declarations, which may be
      // partial. The assumption inspection carries the complete assignment.
      if (side.assumptions === null ? report.status === "complete" :
          !sameJson(side.assumptions.instance,instance)) return false;
      if (side.result && !sameJson(side.result.selection.scope,instance.scope)) return false;
      if (side.replay?.trace) {
        const payload = tracePayload(side.replay.trace);
        if (!sameJson(payload.bindings,instance.bindings)) return false;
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
  const firstDifferentState = path?.first_different_state;
  if (selected.difference !== null && (typeof firstDifferentState !== "number" ||
      !Number.isSafeInteger(firstDifferentState) || firstDifferentState < 0 || firstDifferentState > request.state)) return false;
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
        if (!path.blocked_step || path.blocked_step.call !== path.completed_steps+1 ||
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

/** @param {ContrastReport} report */
function blockedCallMatches(report) {
  const {status,disposition,path} = report.assessment;
  const blocked = path?.blocked_step;
  if (path?.status !== "blocked") return blocked == null && disposition !== "blocked";
  const replay = report.baseline.replay;
  const index = path.completed_steps;
  const property = report.assessment.property;
  if (!blocked || !replay || !property) return false;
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
  if (typeof replay.trace !== "string") return false;
  const witness = tracePayload(replay.trace).witness;
  if (!record(witness) || !Array.isArray(witness.steps)) return false;
  /** @type {unknown} */
  const step = witness.steps[index];
  const [action,args] = Array.isArray(step) ? step : record(step) ? [step.action,step.arguments] : [];
  return action === blocked.action && traceValueMatches(args,blocked.arguments);
}

/**
 * @param {ContrastRequest} request
 * @param {ContrastReport} report
 * @param {string} sourceHash
 * @param {ObservationVerifier} [session]
 */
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
          !session?.matches_observations(JSON.stringify(request.observables),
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
  return report.baseline.replay?.status === "verified" && record(path) && disposition !== null &&
    ["initial_rejected","blocked","loop_open","trigger_absent","response_seen",
      "excluded_by_fairness","survives","no_violation_on_path"].includes(disposition);
}

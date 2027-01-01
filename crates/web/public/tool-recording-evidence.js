import {paid, record, sameJson} from "./tool-evidence-checks.js";

/** @typedef {import("./recording-request.mjs").RecordingRequest} RecordingRequest */
/** @typedef {Extract<RecordingRequest, {operation: "recording_response" | "recording_continuation"}>} FollowupRequest */
/** @typedef {Extract<import("./recording-response-reply.mjs").RecordingResponseReply, {ok: true}>["report"]} ResponseReport */
/** @typedef {Extract<import("./recording-continuation-reply.mjs").RecordingContinuationReply, {ok: true}>["report"]} ContinuationReport */
/** @typedef {(text: string) => Promise<string> | string} Digest */

/**
 * A matched path identifies one possible execution. Checking the original
 * application observations and mapping remains a separate operation.
 * @param {FollowupRequest} request
 * @param {ResponseReport | ContinuationReport} report
 * @param {string} sourceHash
 * @param {string} reportHash
 * @param {Digest} digest
 * @param {string} [model]
 */
export async function recordingMatches(request, report, sourceHash, reportHash, digest, model) {
  try {
    /** @type {unknown} */
    const saved = JSON.parse(request.recording_report);
    if (!record(saved) || !record(saved.result) || !record(saved.result.path)) return false;
    const path = saved.result.path;
    if (saved.source_sha256 !== sourceHash || saved.completion !== "complete" ||
        saved.result.status !== "matched" || !Array.isArray(path.initial) || !Array.isArray(path.steps) ||
        report.kind !== request.operation || report.source_sha256 !== sourceHash ||
        report.recording_report_sha256 !== reportHash || report.scenario !== saved.scenario ||
        report.path_property !== saved.property || report.property !== request.property) return false;

    const work = report.kind === "recording_response" ? [report.setup_work,report.replay_work,report.observation_work]
      : [report.setup_work,report.continuation_work];
    const limit = request.work_limit;
    if (limit == null || !work.every(n => paid(n,limit)) ||
        work.reduce((sum,n) => sum + BigInt(n),0n) > BigInt(limit)) return false;
    if (!sameJson(report.grounding,request.grounding) &&
        !(report.kind === "recording_response" && report.cutoff && report.grounding === null && report.observed_states === 0)) {
      return false;
    }
    if (report.kind === "recording_response") return responseMatches(report,path.steps.length);
    if (request.operation !== "recording_continuation" || report.trigger !== request.trigger) return false;
    const {status} = report.outcome;
    if (status !== "cutoff" && (status === "not_yet_triggered") !== (request.trigger > path.steps.length)) return false;
    if (status !== "fair_failure") {
      return ["not_yet_triggered","discharged","no_fair_failure","cutoff"].includes(status) &&
        !Object.hasOwn(report.outcome,"trace");
    }
    return await loopMatches(request,report.outcome.trace,saved,path,path.steps,sourceHash,digest,model);
  } catch { return false; }
}

/** @param {ResponseReport} report @param {number} stepCount */
function responseMatches(report, stepCount) {
  const {observed_states:count, obligations, cutoff} = report;
  return typeof cutoff === "boolean" && Number.isInteger(count) && count >= 0 &&
    (cutoff ? count < stepCount + 1 : count === stepCount + 1) &&
    Array.isArray(obligations) && obligations.every(({triggered_at:t,responded_at:r},i) => {
      const previous = obligations[i - 1];
      return Number.isInteger(t) && t >= 0 && t < count && (i === 0 || !!previous && t > previous.triggered_at) &&
        (r === null || (Number.isInteger(r) && r >= t && r < count)) &&
        // One response discharges all outstanding triggers for this binding.
        (!previous || (previous.responded_at ?? Infinity) < t || previous.responded_at === r);
    });
}

/** @param {unknown} step @returns {step is {destination: unknown[]}} */
function hasWitnessStep(step) {
  return record(step) && typeof step.action === "string" && Array.isArray(step.arguments) && Array.isArray(step.destination);
}

/**
 * The engine emits compact temporal envelopes. Bind the entire suffix,
 * including loop closure. Semantic replay remains an explicit tool.
 * @param {Extract<FollowupRequest, {operation: "recording_continuation"}>} request
 * @param {string} trace
 * @param {Record<string, unknown>} saved
 * @param {Record<string, unknown>} path
 * @param {readonly unknown[]} pathSteps
 * @param {string} sourceHash
 * @param {Digest} digest
 * @param {string} [model]
 */
async function loopMatches(request, trace, saved, path, pathSteps, sourceHash, digest, model) {
  /** @type {unknown} */
  const envelope = JSON.parse(trace);
  if (!record(envelope)) return false;
  const {payload,version,sha256} = envelope;
  if (version !== 2 || !record(payload) || typeof model !== "string" || payload.model !== model ||
      trace !== JSON.stringify({version,sha256,payload}) ||
      sha256 !== await digest(JSON.stringify(payload))) return false;
  const {witness,lasso} = payload;
  if (!record(witness) || !record(lasso) || !Array.isArray(witness.initial) || !Array.isArray(witness.steps)) return false;
  /** @type {readonly unknown[]} */
  const steps = witness.steps;
  const loopStart = lasso.loop_start;
  if (typeof loopStart !== "number" || !Number.isInteger(loopStart) ||
      loopStart < pathSteps.length || loopStart >= steps.length || !steps.every(hasWitnessStep)) return false;
  const loop = loopStart === 0 ? witness.initial : steps[loopStart - 1]?.destination;
  if (!sameJson(loop,steps.at(-1)?.destination)) return false;
  return payload.source_sha256 === sourceHash && payload.scenario === saved.scenario &&
    payload.property === request.property && record(saved.instance) && sameJson(payload.bindings,saved.instance.bindings) &&
    sameJson(witness.initial,path.initial) && sameJson(steps.slice(0,pathSteps.length),pathSteps) &&
    lasso.trigger === request.trigger && sameJson(lasso.grounding,request.grounding);
}

import {paid, record, sameJson} from "./tool-evidence-checks.js";

/** @typedef {import("./continuation-request.mjs").ContinuationRequest} ContinuationRequest */
/** @typedef {Extract<import("./continuation-reply.mjs").ContinuationReply, {ok: true}>["report"]} ContinuationReport */

/** @param {ContinuationRequest} request @param {ContinuationReport} report @param {string} traceHash @param {string} sourceHash */
export function continuationMatches(request, report, traceHash, sourceHash) {
  if (report.trace_sha256 !== traceHash || report.through !== request.through ||
      request.work_limit == null || !paid(report.work,request.work_limit)) return false;
  const command = request.command;
  if (command.kind === "choices") {
    if (report.kind !== "continuation_choices") return false;
    const {choices, completeness} = report;
    if (!Array.isArray(choices) ||
        choices.length > command.limit ||
        !choices.every(step => typeof step?.action === "string" &&
          Array.isArray(step.arguments) && Array.isArray(step.destination))) return false;
    // After every named edge the engine offers one implicit stutter, even at deadlock.
    const idle = choices.findIndex(step => step.action === "@stutter");
    switch (completeness) {
      case "complete": return idle >= 0 && idle === choices.length - 1 && choices[idle]?.arguments.length === 0;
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
    const original = namedContinuation(request.trace);
    const failure = namedContinuation(report.failure_trace);
    if (!original || !failure) return false;
    const {payload, witness, steps, lasso} = failure;
    const through = request.through;
    return payload.source_sha256 === sourceHash && payload.scenario === request.scenario &&
      payload.property === request.property && payload.model === original.payload.model &&
      sameJson(payload.bindings,original.payload.bindings) &&
      sameJson(witness.initial,original.witness.initial) &&
      lasso.trigger === original.lasso.trigger && sameJson(lasso.grounding,original.lasso.grounding) &&
      sameJson(steps.slice(0,through),original.steps.slice(0,through)) &&
      sameJson(steps[through],command.selected);
  } catch { return false; }
}

// Continuation uses named loop traces. Keep artifact text intact for native
// verification and read only the fields needed to bind the reported branch.
/** @param {string} trace */
function namedContinuation(trace) {
  /** @type {unknown} */
  const envelope = JSON.parse(trace);
  if (!record(envelope) || !record(envelope.payload)) return;
  const payload = envelope.payload;
  const {witness, lasso} = payload;
  if (!record(witness) || !record(lasso) || !Array.isArray(witness.initial) ||
      !Array.isArray(witness.steps) || !Array.isArray(lasso.grounding)) return;
  /** @type {readonly unknown[]} */
  const steps = witness.steps;
  return {payload, witness, lasso, steps};
}

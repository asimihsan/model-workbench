import {paid, record, sameJson} from "./tool-evidence-checks.js";

/** @typedef {Extract<import("./fairness-request.mjs").FairnessRequest, {operation: "inspect_fairness"}>} InspectionRequest */
/** @typedef {Extract<import("./fairness-inspection-reply.mjs").FairnessInspectionReply, {ok: true}>["report"]} InspectionReport */

/** @param {InspectionRequest} request @param {InspectionReport} report @param {string} sourceHash */
export function fairnessInspectionMatches(request, report, sourceHash) {
  if (report?.kind !== "fairness_assumptions_v1" || report.source_sha256 !== sourceHash ||
      report.scenario !== request.scenario || report.property !== request.property ||
      report.work_limit !== request.work_limit) return false;
  const {instance,work,groups,obligations} = report.assumptions;
  if (!paid(work,request.work_limit) || !record(instance) ||
      !Array.isArray(groups) || !Array.isArray(obligations)) return false;
  if (request.instance !== undefined) {
    if (typeof request.instance !== "string") return false;
    /** @type {unknown} */
    const pin = JSON.parse(request.instance);
    if (!record(pin) || !record(pin.payload) || pin.payload.source_sha256 !== sourceHash ||
        !sameJson(pin.payload.instance,instance)) return false;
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

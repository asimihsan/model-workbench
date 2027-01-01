/** @typedef {Extract<import("./check-request.mjs").CheckRequest, {operation: "check"}>} OrdinaryRequest */
/** @typedef {Extract<import("./ordinary-check-reply.mjs").OrdinaryCheckReply, {ok: true}>["report"]} OrdinaryReport */
/** @typedef {Pick<OrdinaryReport, "engine" | "coverage" | "outcome"> & {stats?: Partial<OrdinaryReport["stats"]>}} GenerationEvidence */

const outcomes = new Set(["holds","violation","found","unreachable","instance_found","instance_not_found","cutoff"]);
/** @param {OrdinaryReport} report @param {OrdinaryRequest} request */
export function ordinarySummary(report,request) {
  const {selection,outcome,stats,engine,coverage,execution} = report;
  const options = request.options;
  if (!options || options.work_limit == null) throw Error("Missing ordinary check work allowance");
  const {generation} = options;
  const {canonical_keys} = report;
  if (JSON.stringify(canonical_keys) !== JSON.stringify(options.symmetry?.keys)) throw Error();
  if (!generationMatches(generation,report,!!canonical_keys) ||
      execution.mode !== options.execution || typeof execution.direct_initialization !== "boolean" ||
      !Number.isSafeInteger(execution.direct_actions) || execution.direct_actions < 0 ||
      (execution.mode === "enumerate" && (execution.direct_initialization || execution.direct_actions))) throw Error();
  if (request.operation !== "check" || report.kind !== (request.include_instance ? "check_artifacts_v1" : request.include_trace ? "check_trace_v1" : "check") ||
      typeof selection.model !== "string" || !selection.scope || typeof selection.scope !== "object" ||
      Array.isArray(selection.scope) || request.scenario !== selection.scenario || request.property !== selection.property ||
      !outcomes.has(outcome) || typeof stats.work !== "string" || !/^(0|[1-9][0-9]*)$/.test(stats.work) ||
      BigInt(stats.work) > BigInt(options.work_limit)) throw Error();
  return {status:outcome === "cutoff" ? "cutoff" : "checked",selection,outcome,stats,
    work_limit:options.work_limit, expectation:report.expectation, generation, engine, coverage, execution,
    ...(canonical_keys ? {canonical_keys} : {})};
}

/** @param {NonNullable<OrdinaryRequest["options"]>["generation"]} requested @param {GenerationEvidence} evidence */
export function generationMatches(requested, {engine,coverage,outcome,stats}, canonical = false) {
  if (!["generic","structured"].includes(engine)) return false;
  // Planning can use the entire allowance before either certification.
  const planningCutoff = outcome === "cutoff" &&
    (/** @type {const} */ (["candidates_started","admissible_instances","states","named_edges","transition_work"]))
      .every(key => stats?.[key] === "0");
  if (canonical) {
    if (requested === "projected") return false;
    if (coverage === "labeled") return planningCutoff && engine === "generic";
    if (coverage !== "representatives") return false;
  } else if (coverage !== "labeled" && !(requested === "projected" && coverage === "projected")) {
    return false;
  }
  if (requested === "auto" || requested === "projected" || engine === requested) return true;
  return requested === "structured" && engine === "generic" && !canonical && planningCutoff;
}

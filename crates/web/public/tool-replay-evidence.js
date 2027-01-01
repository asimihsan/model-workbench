import {paid, record, sameJson, selectionMatches, tracePayload} from "./tool-evidence-checks.js";

/** @typedef {Extract<import("./replay-diagram-reply.mjs").ReplayDiagramReply, {ok: true}>["report"]} DiagramReport */
/** @typedef {Extract<import("./replay-reply.mjs").ReplayReply, {ok: true}>["report"]} ReplayReport */
/** @typedef {Extract<import("./verified-check-reply.mjs").VerifiedCheckReply, {ok: true}>["report"]["result"]} VerifiedResult */
/** @typedef {Pick<ReplayReport | DiagramReport, "trace_sha256" | "selection" | "work">} ReplayIdentity */

// Check identities and completeness at the transport boundary. The engine
// alone establishes whether an execution satisfies the source semantics.
/**
 * @param {ReplayIdentity} report
 * @param {ReturnType<typeof tracePayload>} payload
 * @param {string} sourceHash
 * @param {string} traceHash
 * @param {string} limit
 */
function replayIdentity(report, payload, sourceHash, traceHash, limit) {
  return report.trace_sha256 === traceHash &&
    payload.source_sha256 === sourceHash && typeof payload.scenario === "string" &&
    typeof payload.property === "string" && selectionMatches(report.selection,payload) &&
    report.selection.model === payload.model && paid(report.work,limit);
}

// A presentation completeness check for the default renderer. Semantic
// verification still belongs to strict replay in the worker.
/** @param {DiagramReport} diagram @param {readonly unknown[]} [steps] */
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
    const lineMatch = message ?? stutter;
    if (lineMatch) {
      if (closed || lineMatch[1] !== String(count + 1)) return false;
      if (steps) {
        const step = steps[count];
        const action = Array.isArray(step) ? step[0] : record(step) ? step.action : undefined;
        if (!step || (action === "@stutter") !== !!stutter) return false;
      }
      count++;
    }
  }
  return count === expected && closed === !!lasso;
}

// The receiver binds the exact output to both input hashes and the selected view.
// Keep the potentially large witness and loop comparison in the worker.
/**
 * @param {DiagramReport} report
 * @param {string} sourceHash
 * @param {string} traceHash
 * @param {string} limit
 * @param {string} [detail]
 */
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

/**
 * @param {DiagramReport} report
 * @param {string} sourceHash
 * @param {string} traceHash
 * @param {string} limit
 * @param {string} [detail]
 */
export function diagramPresentationMatches(report, sourceHash, traceHash, limit, detail) {
  return diagramReceiptMatches(report,sourceHash,traceHash,limit,detail) && completeDiagram(report);
}

/**
 * @param {DiagramReport} report
 * @param {string} trace
 * @param {string} sourceHash
 * @param {string} traceHash
 * @param {string} limit
 * @param {string} [detail]
 */
export function diagramMatches(report, trace, sourceHash, traceHash, limit, detail) {
  if (!diagramReceiptMatches(report,sourceHash,traceHash,limit,detail)) return false;
  const payload = tracePayload(trace);
  const steps = traceSteps(payload);
  return replayIdentity(report,payload,sourceHash,traceHash,limit) &&
    Array.isArray(steps) && report.steps === steps.length &&
    sameJson(report.lasso, payload.lasso ?? null) &&
    completeDiagram(report,steps);
}

/**
 * @param {ReplayReport} report
 * @param {string} trace
 * @param {string} sourceHash
 * @param {string} traceHash
 * @param {string} limit
 */
export function replayMatches(report, trace, sourceHash, traceHash, limit) {
  if (report.kind !== "replay") return false;
  const payload = tracePayload(trace);
  const steps = traceSteps(payload);
  return replayIdentity(report,payload,sourceHash,traceHash,limit) &&
    Array.isArray(steps) && Array.isArray(report.witness?.initial) && Array.isArray(report.witness.steps) &&
    report.witness.steps.length === steps.length;
}

/** @param {ReturnType<typeof tracePayload>} payload */
function traceSteps(payload) {
  return record(payload.witness) ? payload.witness.steps : undefined;
}


// First-party lessons compare the engine's named trace. Ordinary replay
// additionally accepts positional artifacts, which need Rust normalization.
/** @param {string} trace @param {VerifiedResult} check @param {ReplayReport} replay */
export function lessonWitnessMatches(trace, check, replay) {
  /** @type {unknown} */
  const envelope = JSON.parse(trace);
  if (!record(envelope) || !record(envelope.payload)) return false;
  const payload = envelope.payload;
  return record(payload.witness) && sameJson(payload.witness,check.evidence.witness) &&
    sameJson(payload.lasso ?? null,check.evidence.lasso ?? null) &&
    sameJson(payload.lasso ?? null,replay.lasso ?? null) &&
    sameJson(payload.witness,replay.witness) && Array.isArray(payload.bindings) &&
    sameJson(payload.bindings,check.instance?.bindings) &&
    sameJson(payload.bindings,replay.instance?.bindings) &&
    Array.isArray(check.selection.bindings) && sameJson(check.selection.bindings,replay.selection.bindings);
}

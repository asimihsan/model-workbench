import {record, sameJson, tracePayload} from "./tool-evidence-checks.js";

/** @typedef {Extract<import("./ordinary-check-reply.mjs").OrdinaryCheckReply, {ok: true}>["report"]} OrdinaryReport */
/** @typedef {(text: string) => string | Promise<string>} Digest */

/**
 * A structural counterexample can select a configuration without a trace.
 * For a behavioral witness require the same free choices in both envelopes.
 * @param {Extract<OrdinaryReport, {instance_artifact: string | null}>} report
 * @param {string} sourceHash
 * @param {Digest} digest
 * @param {(text: string) => boolean | Promise<boolean>} validate
 */
export async function ordinaryInstanceMatches(report, sourceHash, digest, validate) {
  const {instance_artifact,selection,outcome} = report;
  const trace = Object.hasOwn(report,"trace") ? report.trace : undefined;
  const selected = ["instance_found","violation","found"].includes(outcome);
  if (instance_artifact === null) return !selected;
  if (!selected) return false;
  /** @type {unknown} */
  const envelope = JSON.parse(instance_artifact);
  if (!record(envelope) || !record(envelope.payload) || !record(envelope.payload.instance) ||
      !await validate(instance_artifact)) return false;
  const {version,sha256,payload} = envelope;
  const {scope,bindings} = envelope.payload.instance;
  return version === 1 && payload.source_sha256 === sourceHash && payload.model === selection.model &&
    payload.origin_scenario === selection.scenario && sameJson(scope,selection.scope) &&
    bindingSubset(selection.bindings,bindings) &&
    (trace == null || sameJson(tracePayload(trace).bindings,bindings)) &&
    JSON.stringify({version,sha256,payload}) === instance_artifact &&
    await digest(JSON.stringify(payload)) === sha256;
}

/**
 * @param {Extract<OrdinaryReport, {trace: string | null}>} report
 * @param {string} sourceHash
 * @param {Digest} digest
 */
export async function ordinaryTraceMatches(report, sourceHash, digest) {
  const {trace,selection,outcome} = report;
  if (trace === null) return outcome !== "found" && !(outcome === "violation" && report.stats.states !== "0");
  if (typeof trace !== "string" || !["found","violation"].includes(outcome)) return false;
  /** @type {unknown} */
  const envelope = JSON.parse(trace);
  if (!record(envelope) || !record(envelope.payload)) return false;
  const {version,payload,sha256} = envelope;
  return (version === 1 ? !Object.hasOwn(payload,"lasso") : version === 2 && record(payload.lasso)) &&
    payload.source_sha256 === sourceHash && payload.model === selection.model &&
    payload.scenario === selection.scenario && payload.property === selection.property &&
    bindingSubset(selection.bindings,payload.bindings) &&
    record(payload.witness) && Array.isArray(payload.witness.initial) && Array.isArray(payload.witness.steps) &&
    JSON.stringify({version,sha256,payload}) === trace && await digest(JSON.stringify(payload)) === sha256;
}

/** @param {unknown} selected @param {unknown} actual */
function bindingSubset(selected, actual) {
  return Array.isArray(selected) && Array.isArray(actual) &&
    selected.every(fixed => actual.some(binding => sameJson(fixed,binding)));
}

// One call per Worker. Compact the engine reply before crossing into the document.
import init, { WorkbenchSession } from "./pkg/engine.js";
import { fairnessInspectionMatches, generationMatches, recordingMatches, bundleMatches, continuationMatches, contrastMatches, diagramMatches, replayMatches } from "./tool-evidence.js";

const encoder = new TextEncoder();
const outcomes = new Set(["holds","violation","found","unreachable","instance_found","instance_not_found","cutoff"]);

async function digest(text) {
  const hash = await crypto.subtle.digest("SHA-256",encoder.encode(text));
  return Array.from(new Uint8Array(hash), b=>b.toString(16).padStart(2,"0")).join("");
}

async function summarize(request, response, sourceHash, session, local = false) {
  if (response.ok === false) {
    const {kind,message,span} = response.error;
    return {status:"diagnostic",kind,span,
      message:message.slice(0,1024),truncated:message.length > 1024};
  }
  const report = response.report;
  if (response.ok !== true) throw Error();
  if (request.operation === "describe" && report.kind === "description") {
    const {model,queries} = report.description;
    if (typeof model !== "string" || !Array.isArray(queries) || !queries.every(q =>
      typeof q.scenario === "string" && typeof q.property === "string" && typeof q.kind === "string")) throw Error();
    const {variables} = report;
    if (!Array.isArray(variables) || !variables.every(v=>typeof v==="string" && v.length) ||
        new Set(variables).size !== variables.length) throw Error();
    const declared = {status:"declared",model,queries,variables};
    if (request.filters) {
      const {scenarios,properties} = request.filters;
      const indices = [];
      const seenScenarios = new Set(), seenProperties = new Set();
      for (const [index,q] of queries.entries()) {
        if (scenarios.length && !scenarios.includes(q.scenario)) continue;
        if (properties.length && !properties.includes(q.property)) continue;
        indices.push(index);
        seenScenarios.add(q.scenario);
        seenProperties.add(q.property);
      }
      const missing = Math.max(0, scenarios.length * properties.length - indices.length);
      if (scenarios.some(s=>!seenScenarios.has(s)) || properties.some(p=>!seenProperties.has(p)) ||
          JSON.stringify(report.selection?.indices) !== JSON.stringify(indices) ||
          report.selection.missing_combinations !== String(missing)) throw Error();
      declared.queries = indices.map(i=>queries[i]);
      declared.selection = {scenarios,properties,indices,missing_combinations:String(missing)};
    }
    if (request.include_reduction_choices) {
      const choices=report.reduction_choices;
      if (!choices || typeof choices!=="object" || Array.isArray(choices) ||
          !Object.entries(choices).every(([sort,members])=>sort && Array.isArray(members) &&
            members.length>=2 && members.every(m=>typeof m==="string" && m) &&
            new Set(members).size===members.length)) throw Error();
      declared.reduction_choices=choices;
    }
    if (request.include_fairness_groups) {
      const groups = report.fairness_groups;
      if (!Array.isArray(groups) || groups.length !== queries.length ||
          !groups.every((id,i)=>id===null || (queries[i].kind==="temporal" &&
            Number.isSafeInteger(id) && id>=0 && id<=i))) throw Error();
      declared.fairness_groups = groups;
    }
    if (request.include_action_locations) {
      const {locations} = report;
      const inventory = JSON.stringify(locations);
      if (encoder.encode(inventory).length > 65536) return {status:"output_limit"};
      if (locations?.source_sha256 !== sourceHash ||
          !session.matches_action_locations(request.source,inventory)) throw Error();
      declared.locations = locations;
    }
    return declared;
  }
  if (request.operation === "inspect_fairness") {
    const pin = request.instance === undefined ? null : await digest(request.instance);
    if (report?.pin_sha256 !== pin || !fairnessInspectionMatches(request,report,sourceHash)) throw Error();
    return {status:"inspected",report};
  }
  if (request.operation === "inspect_property") {
    const serialized = JSON.stringify(report);
    if (encoder.encode(serialized).length > 65536) return {status:"output_limit"};
    if (!session.matches_inspection(request.source,request.scenario,request.property,
        BigInt(request.work_limit),serialized)) throw Error();
    const {status,diagnostic} = report.influence;
    return {status:status === "known" ? "inspected" : diagnostic === "cutoff" ? "cutoff" : "unknown",report};
  }
  if (request.operation === "check_verified") {
    // Reject oversized reports before decoding them again in the protocol reader.
    const serialized = JSON.stringify(report);
    if (encoder.encode(serialized).length > 65536) return {status:"output_limit"};
    const {result,trace,instance_artifact} = report;
    if (report.kind !== "verified_check" || Object.hasOwn(report,"canonical_keys") || result.source_sha256 !== sourceHash ||
        result.selection.scenario !== request.scenario || result.selection.property !== request.property ||
        result.work_limit !== request.options.work_limit || result.solver.requested !== request.solver ||
        (result.instance === null ? instance_artifact !== null : typeof instance_artifact !== "string") ||
        (result.evidence.witness == null ? trace !== null : typeof trace !== "string") ||
        !session.matches_verified_evidence(request.source,serialized,request.instance)) throw Error();
    return {status:result.verdict === "cutoff" ? "cutoff" : "checked", report};
  }
  if (["invariant_coverage","pending_coverage"].includes(request.operation)) {
    const serialized = JSON.stringify(report);
    if (encoder.encode(serialized).length > 65536) return {status:"output_limit"};
    if (report.kind !== request.operation+"_v1" || report.source_sha256 !== sourceHash ||
        report.scenario !== request.scenario || report.property !== request.property ||
        report.work_limit !== request.work_limit || !session.matches_coverage(request.source,serialized)) throw Error();
    return {status:report.verdict === "cutoff" ? "cutoff" : "checked",report};
  }
  if (request.operation === "check_recording") {
    const schema = request.mapping_kind === "operation"
      ? "model-workbench/operation-recording-check/v1" : "model-workbench/recording-check/v1";
    // The engine checks the complete saved-report contract before returning it.
    if (report.schema !== schema || report.source_sha256 !== sourceHash ||
        report.scenario !== request.scenario || report.work_limit !== request.work_limit ||
        report.mapping_sha256 !== await digest(request.mapping) ||
        report.recording_sha256 !== await digest(request.recording) ||
        !["matched","mismatch","unresolved"].includes(report.result.status)) throw Error();
    return {status:report.result.status,report};
  }
  if (request.operation === "recording_response" || request.operation === "recording_continuation") {
    const model = report.outcome?.status === "fair_failure"
      ? JSON.parse(session.execute(JSON.stringify({operation:"describe",source:request.source}))).report.description.model
      : undefined;
    if (!await recordingMatches(request,report,sourceHash,await digest(request.recording_report),digest,model)) throw Error();
    const status = request.operation === "recording_response"
      ? (report.cutoff ? "cutoff" : "observed") : report.outcome.status;
    return {status,report};
  }
  if (request.operation === "continuation") {
    if (!continuationMatches(request, report, await digest(request.trace), sourceHash)) throw Error();
    const status = request.command.kind === "choices" ? report.completeness : report.outcome;
    return {status, report};
  }
  if (request.operation === "replay_diagram") {
    const serialized = JSON.stringify(report);
    if (encoder.encode(serialized).length > 65536) return {status:"output_limit"};
    if (!diagramMatches(report, request.trace, sourceHash, await digest(request.trace), request.work_limit, request.detail) ||
        !session.matches_diagram(request.source,serialized)) throw Error();
    return {status:"replayed_diagram",report};
  }
  if (request.operation === "replay") {
    const serialized = JSON.stringify(report);
    if (!local && encoder.encode(serialized).length > 65536) return {status:"output_limit"};
    const guards = request.guard_work_limit !== undefined && report.lasso != null;
    if (Object.hasOwn(report,"guards") !== guards ||
        (guards && report.guards?.work_limit !== request.guard_work_limit) ||
        Object.hasOwn(report,"fairness") !== (request.explain_fairness === true) ||
        !replayMatches(report, request.trace, sourceHash, await digest(request.trace), request.work_limit) ||
        !session.matches_replay_evidence(request.source,request.trace,serialized)) throw Error();
    return {status:"valid_replay", work_limit:request.work_limit, report};
  }
  if (request.operation === "contrast") {
    if (!contrastMatches(request, report, sourceHash, session)) throw Error();
    // A compact tool response must not attest to a call we cannot bind.
    if (report.assessment.path?.status === "blocked" && report.baseline.replay.trace_omitted) {
      return {status:"output_limit"};
    }
    return {status:report.status,report};
  }
  const {selection,outcome,stats,engine,coverage,execution} = report;
  const {generation} = request.options;
  const {canonical_keys} = report;
  if (JSON.stringify(canonical_keys) !== JSON.stringify(request.options.symmetry?.keys)) throw Error();
  if (!generationMatches(generation,report,!!canonical_keys) ||
      execution.mode !== request.options.execution || typeof execution.direct_initialization !== "boolean" ||
      !Number.isSafeInteger(execution.direct_actions) || execution.direct_actions < 0 ||
      (execution.mode === "enumerate" && (execution.direct_initialization || execution.direct_actions))) throw Error();
  if (request.operation !== "check" || report.kind !== "check" ||
      typeof selection.model !== "string" || !selection.scope || typeof selection.scope !== "object" ||
      Array.isArray(selection.scope) || request.scenario !== selection.scenario || request.property !== selection.property ||
      !outcomes.has(outcome) || typeof stats.work !== "string" || !/^(0|[1-9][0-9]*)$/.test(stats.work) ||
      BigInt(stats.work) > BigInt(request.options.work_limit)) throw Error();
  return {status:outcome === "cutoff" ? "cutoff" : "checked",selection,outcome,stats,
    work_limit:request.options.work_limit, expectation:report.expectation, generation, engine, coverage, execution,
    ...(canonical_keys ? {canonical_keys} : {})};
}

async function resolveBundle({entry,bundle}, session) {
  // Require one complete JSON value before embedding it. Preserve duplicate
  // keys and original escapes for the engine's strict decoder.
  let manifest;
  try { manifest = JSON.parse(bundle); } catch { return {status:"invalid_input"}; }
  const wire = `{"operation":"resolve_bundle","entry":${JSON.stringify(entry)},"bundle":${bundle}}`;
  const response = JSON.parse(session.execute(wire));
  const bundle_sha256 = await digest(bundle);
  if (response.ok === false) {
    return {...await summarize({operation:"resolve_bundle"},response),entry,bundle_sha256};
  }
  const report = response.report;
  if (response.ok !== true || !await bundleMatches(entry,manifest,report,digest)) throw Error();
  return {status:"resolved",entry,bundle_sha256,source_sha256:await digest(report.source),report};
}

// Reuse one parsed document and the same evidence checks as individual calls.
// Never return a successful prefix if the full answer would exceed the wire cap.
async function checkAll({source,solver,work_limit,scenarios,properties}, sourceHash, session) {
  const execute = request => summarize(request,
    JSON.parse(session.execute(JSON.stringify(request))),sourceHash,session);
  const filters = scenarios || properties ? {scenarios:scenarios ?? [],properties:properties ?? []} : undefined;
  const declared = await execute({operation:"describe",source,include_variables:true,filters});
  if (declared.status !== "declared") return declared;
  const count = declared.queries.length;
  if (!count) return {status:"no_queries"};
  if (count > 32 || count * Number(work_limit) > 5000000)
    return {status:"batch_limit",count};
  const rows = [];
  let remaining = 65536;
  for (const query of declared.queries) {
    const {scenario,property} = query;
    const result = await execute({operation:"check_verified",source,scenario,property,
      solver,options:{work_limit}});
    if (result.status === "output_limit") return result;
    const row = {query,...result};
    remaining -= encoder.encode(JSON.stringify(row)).length;
    if (remaining < 0) return {status:"output_limit"};
    rows.push(row);
  }
  return {status:rows.every(row=>row.status === "checked") ? "checked" : "incomplete",
    solver,work_limit,rows,...(filters ? {selection:declared.selection} : {})};
}

function send(result) {
  self.postMessage(encoder.encode(JSON.stringify(result)).length <= 65536 ? result : {status:"output_limit"});
}

self.onmessage = async ({data}) => {
  try {
    await init();
    const session = new WorkbenchSession();
    if (data.operation === "resolve_bundle") return send(await resolveBundle(data,session));
    const sourceHash = await digest(data.source);
    // The local viewer needs only a receipt. Validate the full witness in
    // this worker before applying the cross-document response limit.
    const local = data.operation === "local_replay";
    const shortening = data.operation === "local_shorten";
    const request = local ? {...data,operation:"replay"} :
      shortening ? {...data,operation:"shorten_loop"} : data;
    let result;
    if (request.operation === "check_all") {
      result = await checkAll(request,sourceHash,session);
    } else {
      const raw = session.execute(JSON.stringify(request));
      const reply = JSON.parse(raw);
      const receipt = ["shorten_loop","compare_fairness","relax_fairness","inspect_reduction","check_reduced_safety"].includes(request.operation);
      if (reply.ok && (request.include_fairness_groups || request.include_reduction_choices || request.operation === "inspect_fairness" ||
          request.operation === "contrast" || receipt) &&
          session.presentation_sha256() !== await digest(raw)) throw Error();
      if (reply.ok && receipt) {
        const packet = {raw,presentation_sha256:session.presentation_sha256()};
        // Structured clone transfers raw JSON as a string. Serializing the
        // packet again would count escaping that never crosses this boundary.
        // The receiver also bounds the actual tool result after verification.
        if (shortening || encoder.encode(raw).length + packet.presentation_sha256.length <= 65536) {
          self.postMessage(packet);
        } else {
          self.postMessage({status:"output_limit"});
        }
        return;
      }
      result = await summarize(request,reply,sourceHash,session,local);
    }
    if (local && result.status === "valid_replay") {
      self.postMessage({status:"replay_receipt",steps:result.report.witness.steps.length,work:result.report.work});
      return;
    }
    result.source_sha256 = sourceHash;
    send(result);
  } catch {
    self.postMessage({status:"execution_error"});
  }
};

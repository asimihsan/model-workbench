import {sealSummary} from "./tool-summary.js";
// One call per Worker. Compact the engine reply before crossing into the document.
import init, { WorkbenchSession } from "./pkg/engine.js";
import { ordinaryPacketLimit, ordinarySummary, usesReceipt, fairnessInspectionMatches, recordingMatches, bundleMatches, continuationMatches, contrastMatches, diagramMatches, replayMatches } from "./tool-evidence.js";

const encoder = new TextEncoder();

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
  if (request.operation === "recording_response" || request.operation === "recording_continuation") {
    let model;
    if (report.outcome?.status === "fair_failure") {
      const {describeReply} = await import("./describe-transport.js");
      const description = await describeReply(session,{operation:"describe",source:request.source},digest);
      if (!description.ok) throw Error();
      model = description.report.description.model;
    }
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
  return ordinarySummary(report,request);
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

// Check the original response before selecting fields for any tool,
// whether the check runs alone or as a row of a larger investigation.
async function engineReply(session,request) {
  if (request.operation === "check" || request.operation === "check_verified" ||
      request.operation === "check_pinned") {
    const {checkReply} = await import("./check-transport.js");
    const result = await checkReply(session,request,digest);
    return {...result,receipt:usesReceipt(request)};
  }
  if (request.operation === "continuation") {
    const {continuationReply} = await import("./continuation-transport.js");
    const result = await continuationReply(session,request,digest);
    return {...result,receipt:usesReceipt(request)};
  }
  if (request.operation === "contrast") {
    const {contrastReply} = await import("./contrast-transport.js");
    const result = await contrastReply(session,request,digest);
    return {...result,receipt:usesReceipt(request)};
  }
  if (["compare_fairness","inspect_fairness","relax_fairness"].includes(request.operation)) {
    const {fairnessReply} = await import("./fairness-transport.js");
    const result = await fairnessReply(session,request,digest);
    return {...result,receipt:usesReceipt(request)};
  }
  if (request.operation === "inspect_reduction" || request.operation === "check_reduced_safety") {
    const {reductionReply} = await import("./reduction-transport.js");
    const result = await reductionReply(session,request,digest);
    return {...result,receipt:usesReceipt(request)};
  }
  if (["inspect_property","invariant_coverage","pending_coverage"].includes(request.operation)) {
    const {observationReply} = await import("./observation-transport.js");
    const result = await observationReply(session,request,digest);
    return {...result,receipt:usesReceipt(request)};
  }
  if (["check_recording","recording_response","recording_continuation"].includes(request.operation)) {
    const {recordingReply} = await import("./recording-transport.js");
    const result = await recordingReply(session,request,digest);
    return {...result,receipt:usesReceipt(request)};
  }
  if (["replay","replay_diagram","shorten_loop"].includes(request.operation)) {
    const {replayReply} = await import("./replay-transport.js");
    const result = await replayReply(session,request,digest);
    return {...result,receipt:usesReceipt(request)};
  }
  const raw = session.execute(JSON.stringify(request));
  const reply = JSON.parse(raw);
  const receipt = usesReceipt(request);
  const requiresDigest = reply.ok && receipt;
  const presentationSha256 = requiresDigest ? session.presentation_sha256() : undefined;
  if (requiresDigest && presentationSha256 !== await digest(raw)) throw Error();
  return {raw,reply,receipt,presentationSha256};
}

// Reuse one parsed document and the same evidence checks as individual calls.
// Never return a successful prefix if the full answer would exceed the wire cap.
async function checkBatch({operation,source,solver,work_limit,scenarios,properties,property,share_safety=true}, sourceHash, session) {
  const execute = async request => {
    if (request.operation === "describe") {
      const {describe} = await import("./describe-transport.js");
      return describe(session,request,sourceHash,digest);
    }
    const {reply} = await engineReply(session,request);
    return summarize(request,reply,sourceHash,session);
  };
  if (operation === "compare_scenarios") {
    const queries = scenarios.map(scenario=>({scenario,property}));
    return checkedRows(queries,source,solver,work_limit,execute,{baseline:scenarios[0]});
  }
  const filters = scenarios || properties ? {scenarios:scenarios ?? [],properties:properties ?? []} : undefined;
  const declared = await execute({operation:"describe",source,include_variables:true,filters});
  if (declared.status !== "declared") return declared;
  return checkedRows(declared.queries,source,solver,work_limit,execute,
    {...(filters ? {selection:declared.selection} : {}),share_safety_requested:share_safety,shared_groups:"0"},
    async group => {
      const request = {operation:"study_safety_batch",source,solver,work_limit,
        share_safety:true,include_instances:true,
        filters:{scenarios:[group[0].scenario],properties:group.map(q=>q.property)}};
      const {studyReply, isOutputLimit} = await import("./study-transport.js");
      const {loadCheckValidator} = await import("./check-bindings/load-check-validator.mjs");
      const validate = await loadCheckValidator("study-safety-batch-v1");
      const reply = await studyReply(session,request,validate,digest);
      if (!reply.ok && isOutputLimit(reply)) return {failure:{status:"output_limit"}};
      if (!reply.ok) return {failure:await summarize(request,reply,sourceHash,session)};
      const report = reply.report;
      if (report.source_sha256 !== sourceHash ||
          report.work_limit_per_query !== work_limit || report.share_safety_requested !== true ||
          !["0","1"].includes(report.shared_groups) || report.rows.length !== group.length) throw Error();
      return {groups:Number(report.shared_groups),rows:report.rows.map((row,i)=> {
        const {scenario,property,kind,expectation} = group[i];
        if (row.query.scenario !== scenario || row.query.property !== property ||
            row.query.kind !== kind || (row.query.expectation ?? null)!==(expectation ?? null)) throw Error();
        return () => summarize({operation:"check_verified",source,scenario,property,solver,options:{work_limit}},
          singleReply(row),sourceHash,session);
      })};
    });
}

// Restore the single-check wire shape before validating evidence, including
// the numeric source offsets used by ordinary diagnostics.
function singleReply({check,trace,instance_artifact}) {
  if (check.status === "error" && trace === null ||
      check.status === "checked" && trace?.status === "error") {
    const {kind,message,span} = (check.status === "error" ? check : trace).diagnostic;
    return {ok:false,error:{kind,message,span:span ? {end:Number(span.end),start:Number(span.start)} : null}};
  }
  if (check.status !== "checked" || (trace !== null && trace.status !== "encoded")) throw Error();
  return {ok:true,report:{instance_artifact:instance_artifact ?? null,kind:"verified_check",
    result:check.result,trace:trace?.artifact ?? null}};
}

// Name filters select all matching declarations, including duplicates outside
// this slice. Keep repeated questions on the independent path.
function safetyPrefix(queries,start) {
  let end=start;
  while (end<queries.length && end-start<8) {
    const q=queries[end];
    if (q.scenario!==queries[start].scenario || !["invariant","transition_invariant"].includes(q.kind) ||
        queries.some((other,i)=>i!==end && other.scenario===q.scenario && other.property===q.property)) break;
    end++;
  }
  return queries.slice(start,end);
}

// Compare fixed inputs only. A witness can pick a value for a free
// constant, but that choice does not make it a scenario binding.
function changes(first,current) {
  if (!first || !current) return null;
  const bindings = selection => new Map(selection.bindings.map(({name,value})=>[name,value]));
  const scope = selection => new Map(Object.entries(selection.scope));
  function changed(read) {
    const a=read(first), b=read(current);
    return Array.from(new Set([...a.keys(),...b.keys()])).sort().filter(name=>
      JSON.stringify(a.get(name))!==JSON.stringify(b.get(name)));
  }
  return {scope:changed(scope),bindings:changed(bindings)};
}

async function checkedRows(queries,source,solver,work_limit,execute,metadata,shared) {
  const count = queries.length;
  if (!count) return {status:"no_queries"};
  if (count > 32 || count * Number(work_limit) > 5000000)
    return {status:"batch_limit",count};
  const rows = [];
  let remaining = 65536;
  let pending = [];
  for (const query of queries) {
    if (!pending.length && metadata.share_safety_requested && solver !== "owned") {
      const group = safetyPrefix(queries,rows.length);
      if (group.length > 1) {
        const batch = await shared(group);
        if (batch.failure) return batch.failure;
        metadata.shared_groups = String(Number(metadata.shared_groups) + batch.groups);
        pending = batch.rows;
      }
    }
    const {scenario,property} = query;
    const result = pending.length ? await pending.shift()() : await execute({operation:"check_verified",source,scenario,property,
      solver,options:{work_limit}});
    if (result.status === "output_limit") return result;
    const row = {query,...result};
    if (metadata.baseline !== undefined) {
      const baseline = rows.length ? rows[0] : row;
      row.changes = changes(baseline.report?.result.selection,row.report?.result.selection);
    }
    remaining -= encoder.encode(JSON.stringify(row)).length;
    if (remaining < 0) return {status:"output_limit"};
    rows.push(row);
  }
  return {status:rows.every(row=>row.status === "checked") ? "checked" : "incomplete",
    solver,work_limit,rows,...metadata};
}

function send(result) {
  self.postMessage(encoder.encode(JSON.stringify(result)).length <= 65536 ? result : {status:"output_limit"});
}

self.onmessage = async ({data}) => {
  try {
    await init();
    const session = new WorkbenchSession();
    if (data.operation === "resolve_bundle") return self.postMessage(await sealSummary(data,await resolveBundle(data,session)));
    const sourceHash = await digest(data.source);
    // The local viewer needs only a receipt. Validate the full witness in
    // this worker before applying the cross-document response limit.
    const local = data.operation === "local_replay";
    const shortening = data.operation === "local_shorten";
    const request = local ? {...data,operation:"replay"} :
      shortening ? {...data,operation:"shorten_loop"} : data;
    let result;
    if (request.operation === "check_all" || request.operation === "compare_scenarios") {
      result = await checkBatch(request,sourceHash,session);
    } else if (request.operation === "describe") {
      const {describe} = await import("./describe-transport.js");
      result = await describe(session,request,sourceHash,digest);
    } else {
      const {raw,reply,receipt,presentationSha256} = await engineReply(session,request);
      if (reply.ok && receipt) {
        const packet = {raw,presentation_sha256:presentationSha256};
        // Structured clone transfers raw JSON as a string. Serializing the
        // packet again would count escaping that never crosses this boundary.
        // The receiver also bounds the actual tool result after verification.
        // Leave fixed space for the ordinary wire envelope and its digest.
        // The receiver enforces 64 KiB on the actual exported answer.
        const packetLimit = request.operation === "check" ? ordinaryPacketLimit : 65536;
        if (shortening || encoder.encode(raw).length + packet.presentation_sha256.length <= packetLimit) {
          if (["invariant_coverage","pending_coverage"].includes(request.operation) &&
              !session.matches_coverage(request.source,JSON.stringify(reply.report))) throw Error();
          if (request.operation === "replay_diagram" &&
              (!session.matches_diagram(request.source,JSON.stringify(reply.report)) ||
               !diagramMatches(reply.report,request.trace,sourceHash,await digest(request.trace),
                 request.work_limit,request.detail))) throw Error();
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
    if (local || shortening || usesReceipt(request)) send(result);
    else self.postMessage(await sealSummary(request,result));
  } catch {
    self.postMessage({status:"execution_error"});
  }
};

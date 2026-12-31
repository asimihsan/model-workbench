// Validate the native reduction-plan/v1 receipt. This admits a plan only.
// It cannot establish a semantic result or authorize reusing the plan.
const reasons = new Set(["observation_mode","query_kind","fixed_configuration","transition_form",
  "dependency_footprint","argument_layout","symmetry_class","symmetry_layout","symmetry_lift",
  "symmetry_certificate"]);
const diagnostics = new Set(["input","unsupported","evaluation","cutoff","no_instance",
  "no_initial_state","invalid_replay"]);
const fields = (object,...keys) => object!==null && typeof object==="object" &&
  !Array.isArray(object) && Object.keys(object).length===keys.length &&
  keys.every(key=>Object.hasOwn(object,key));
const optionalText = value => value===null || typeof value==="string";

export function reductionStatus(report, paid) {
  if (!fields(report,"schema","engine","source_sha256","request","work","decision") ||
      report.schema!=="model-workbench/reduction-plan/v1" ||
      !fields(report.engine,"version","revision") || typeof report.engine.version!=="string" ||
      !optionalText(report.engine.revision) || !paid(report.work,report.request.work_limit)) throw Error();
  const {decision,work,request} = report;
  const cap = request.analysis_work_limit;
  switch (decision.status) {
    case "ready": {
      const {required_state,omitted_state} = decision;
      if (!fields(decision,"status","required_state","omitted_state") || work==="0" || cap==="0" ||
          !Array.isArray(required_state) || !Array.isArray(omitted_state)) throw Error();
      const names = [...required_state,...omitted_state];
      if (new Set(names).size!==names.length || !names.every(n=>typeof n==="string" && n)) throw Error();
      break;
    }
    case "declined":
      if (!fields(decision,"status","reason","detail") || !reasons.has(decision.reason) ||
          !optionalText(decision.detail)) throw Error();
      break;
    case "cutoff":
      if (!fields(decision,"status","phase") ||
          !["planning","dependency_analysis"].includes(decision.phase)) throw Error();
      if (decision.phase==="dependency_analysis" && cap!==undefined &&
          (BigInt(work)<=BigInt(cap) || BigInt(work)>=BigInt(request.work_limit))) throw Error();
      break;
    case "error": {
      const diagnostic = decision.diagnostic;
      if (!fields(decision,"status","diagnostic") || !fields(diagnostic,"kind","message","span") ||
          !diagnostics.has(diagnostic.kind) || typeof diagnostic.message!=="string") throw Error();
      const {span} = diagnostic;
      if (span!==null && (!fields(span,"start","end") ||
          !paid(span.end,"18446744073709551615") || !paid(span.start,span.end))) throw Error();
      break;
    }
    case "no_admissible_configuration":
      if (!fields(decision,"status")) throw Error();
      break;
    default: throw Error();
  }
  return decision.status;
}

// Bind the engine's portable report to this call, including the exact
// trace text. Replay remains an independent operation on the original source.
export async function reducedStatus(run,input,sourceHash,digest,paid,sameJson) {
  const expected={...input,trace_requested:true};
  if (input.classes.length) expected.binding_strategy="membership";
  const {report,trace}=run;
  if (!fields(run,"kind","report","trace") || run.kind!=="reduced_safety_v1" ||
      report.schema!=="model-workbench/reduced-safety-check/v1" ||
      report.source_sha256!==sourceHash || !sameJson(expected,report.request) ||
      !fields(report.check,"status","result") || report.check.status!=="checked") throw Error();
  const {work,verdict,representatives,generated_named_edges,expectation,judgement}=report.check.result;
  if (!paid(work.used,input.work_limit) || !paid(work.analysis,work.used) ||
      !paid(work.replay,BigInt(work.used)-BigInt(work.analysis)) ||
      ![representatives,generated_named_edges].every(n=>paid(n,"18446744073709551615"))) throw Error();
  const reached=representatives!=="0";
  const planning=verdict.kind==="cutoff" && ["planning","dependency_analysis"].includes(verdict.reason);
  if (reached ? planning || BigInt(work.analysis)+BigInt(work.replay)>=BigInt(work.used)
              : generated_named_edges!=="0") throw Error();
  if (![null,"holds","violation"].includes(expectation) ||
      judgement!==(expectation===null ? null : verdict.kind==="cutoff" ? "unresolved" :
        expectation===verdict.kind ? "met" : "unmet")) throw Error();
  if (input.analysis_work_limit!==undefined && (
      (!input.classes.length && !paid(work.analysis,input.analysis_work_limit)) ||
      (!planning && input.analysis_work_limit==="0"))) throw Error();
  if (verdict.kind==="violation") {
    if (!fields(verdict,"kind","replayed_steps") || !paid(verdict.replayed_steps,generated_named_edges) ||
        BigInt(verdict.replayed_steps)>=BigInt(representatives) ||
        BigInt(verdict.replayed_steps)>=BigInt(work.replay)) throw Error();
    if (report.trace.status==="failed") {
      if (trace!==null || typeof report.trace.diagnostic.message!=="string") throw Error();
    } else {
      if (report.trace.status!=="saved" || typeof trace!=="string" ||
          report.trace.sha256!==await digest(trace)) throw Error();
      const {version,payload,sha256}=JSON.parse(trace);
      // Hash the emitted bytes. Parsing and reserializing can change numbers.
      const prefix=`{"version":1,"sha256":"${sha256}","payload":`;
      if (version!==1 || payload.source_sha256!==sourceHash || payload.property!==input.property ||
          payload.scenario!==input.scenario || !Array.isArray(payload.witness.steps) ||
          String(payload.witness.steps.length)!==verdict.replayed_steps ||
          !trace.startsWith(prefix) || !trace.endsWith("}") ||
          sha256!==await digest(trace.slice(prefix.length,-1))) throw Error();
    }
  } else {
    if (trace!==null || report.trace.status!=="unavailable") throw Error();
    if (verdict.kind==="holds") {
      if (!fields(verdict,"kind") || representatives==="0" || work.replay!=="0") throw Error();
    } else if (verdict.kind!=="cutoff" || !fields(verdict,"kind","reason") ||
        !["planning","dependency_analysis","traversal","retention","replay"].includes(verdict.reason) ||
        (verdict.reason==="replay" ? !reached : work.replay!=="0")) throw Error();
  }
  return verdict.kind;
}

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

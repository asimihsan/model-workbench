// A Rollback workspace contains the edited model and, at most, one saved trace.
export const modelFile = "rollback.model";
export const traceFile = "rollback.trace.json";
const maxSourceBytes = 256 * 1024;
export const maxTraceBytes = 1024 * 1024;
const utf8 = new TextEncoder();

function identifier(value, label) {
  if (!/^[A-Za-z_][A-Za-z_0-9]{0,127}$/.test(value)) {
    throw new Error(label + " must be a model identifier.");
  }
  return value;
}

export function workspaceCommand({operation, scenario, property, alternative, work}, source, saved, ceiling) {
  if (!source.trim() || utf8.encode(source).length > maxSourceBytes) {
    throw new Error("Enter a model of at most 256 KiB.");
  }
  if (!/^(0|[1-9][0-9]{0,15})$/.test(work) || BigInt(work) > BigInt(ceiling)) {
    throw new Error("Enter a work limit from 0 to " + ceiling + ".");
  }
  const budget = ["--work-limit", work];
  if (operation === "check") {
    const selected = identifier(scenario, "Scenario");
    const queried = identifier(property, "Property");
    return {
      request: {operation, source, scenario: selected, property: queried, options: {work_limit: work}},
      args: [operation, modelFile, "--scenario", selected, "--property", queried, "--solver", "exhaustive", ...budget,
        ...(saved ? [] : ["--trace", traceFile])],
    };
  }
  if (operation !== "replay" && operation !== "contrast") throw new Error("Choose a supported command.");
  if (!saved || saved.source !== source) throw new Error("Run a check and save a trace for the current model first.");
  if (operation === "replay") {
    return {
      request: {operation, source, trace: saved.trace, work_limit: work},
      args: [operation, modelFile, traceFile, ...budget],
    };
  }
  const compared = identifier(alternative, "Alternative scenario");
  if (compared === saved.selection.scenario) throw new Error("Choose a different alternative scenario.");
  const baseline = saved.selection.scenario;
  const queried = saved.selection.property;
  return {
    request: {operation, source, mode: "behavior", baseline, alternative: compared,
      property: queried, baseline_trace: saved.trace, work_limit: work},
    args: [operation, modelFile, "--mode", "behavior", "--baseline", baseline, "--alternative", compared,
      "--property", queried, "--baseline-trace", traceFile, ...budget],
  };
}

export async function workspaceSourceDigest(source) {
  const digest = await crypto.subtle.digest("SHA-256", utf8.encode(source));
  return Array.from(new Uint8Array(digest), byte => byte.toString(16).padStart(2, "0")).join("");
}

export function savedWorkspaceTrace(request, report, sourceDigest) {
  if (!["violation", "found"].includes(report.outcome) || !Array.isArray(report.witness?.steps)
      || typeof report.trace !== "string" || utf8.encode(report.trace).length > maxTraceBytes) return;
  const payload = JSON.parse(report.trace).payload;
  if (!/^[a-f0-9]{64}$/.test(payload?.source_sha256)
      || payload.source_sha256 !== sourceDigest
      || payload.scenario !== request.scenario || payload.property !== request.property) {
    throw new Error("Trace does not belong to this check.");
  }
  return {source: request.source, trace: report.trace, selection: report.selection, witness: report.witness};
}

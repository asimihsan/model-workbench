// A Rollback workspace contains the edited model and, at most, one saved trace.
export const modelFile = "rollback.model";
export const maxSourceBytes = 256 * 1024;
export const maxTraceBytes = 1024 * 1024;
const utf8 = new TextEncoder();

function identifier(value, label) {
  if (!/^[A-Za-z_][A-Za-z_0-9]{0,127}$/.test(value)) {
    throw new Error(label + " must be a model identifier.");
  }
  return value;
}

export function workspaceFiles(filename = modelFile) {
  const model = /^[A-Za-z_0-9][A-Za-z_0-9.-]{0,127}\.model$/.test(filename)
    ? filename : "workspace.model";
  return {model, trace: model.replace(/\.model$/, ".trace.json")};
}

export async function readWorkspaceModel(file) {
  if (!file.size || file.size > maxSourceBytes) throw new Error("Choose a model of at most 256 KiB.");
  let source;
  try {
    source = new TextDecoder("utf-8", {fatal: true, ignoreBOM: true}).decode(await file.arrayBuffer());
  } catch {
    throw new Error("Could not read the model as UTF-8 text.");
  }
  if (!source.trim()) throw new Error("The model file is empty.");
  return {source, filename: workspaceFiles(file.name).model};
}

export function requireWorkspaceSource(source) {
  if (source.length > maxSourceBytes || !source.trim() || utf8.encode(source).length > maxSourceBytes) {
    throw new Error("Enter a model of at most 256 KiB.");
  }
}

export function workspaceCommand({operation, scenario, property, alternative, work}, source, saved, ceiling, filename) {
  requireWorkspaceSource(source);
  if (!/^(0|[1-9][0-9]{0,15})$/.test(work) || BigInt(work) > BigInt(ceiling)) {
    throw new Error("Enter a work limit from 0 to " + ceiling + ".");
  }
  const budget = ["--work-limit", work];
  const files = workspaceFiles(filename);
  if (operation === "check") {
    const selected = identifier(scenario, "Scenario");
    const queried = identifier(property, "Property");
    return {
      request: {operation, source, scenario: selected, property: queried, options: {work_limit: work}},
      args: [operation, files.model, "--scenario", selected, "--property", queried, "--solver", "exhaustive", ...budget,
        ...(saved ? [] : ["--trace", files.trace])],
    };
  }
  if (operation !== "replay" && operation !== "contrast") throw new Error("Choose a supported command.");
  if (!saved || saved.source !== source) throw new Error("Run a check and save a trace for the current model first.");
  if (operation === "replay") {
    return {
      request: {operation, source, trace: saved.trace, work_limit: work},
      args: [operation, files.model, files.trace, ...budget],
    };
  }
  const compared = identifier(alternative, "Alternative scenario");
  if (compared === saved.selection.scenario) throw new Error("Choose a different alternative scenario.");
  const baseline = saved.selection.scenario;
  const queried = saved.selection.property;
  return {
    request: {operation, source, mode: "behavior", baseline, alternative: compared,
      property: queried, baseline_trace: saved.trace, work_limit: work},
    args: [operation, files.model, "--mode", "behavior", "--baseline", baseline, "--alternative", compared,
      "--property", queried, "--baseline-trace", files.trace, ...budget],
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

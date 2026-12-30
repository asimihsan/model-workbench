// One call per Worker. Compact the engine reply before crossing into the document.
import init, { WorkbenchSession } from "./pkg/engine.js";

const encoder = new TextEncoder();
const outcomes = new Set(["holds","violation","found","unreachable","instance_found","instance_not_found","cutoff"]);

function summarize(request, response) {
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
    return {status:"declared",model,queries};
  }
  const {selection,outcome,stats} = report;
  if (request.operation !== "check" || report.kind !== "check" ||
      typeof selection.model !== "string" || !selection.scope || typeof selection.scope !== "object" ||
      Array.isArray(selection.scope) || request.scenario !== selection.scenario || request.property !== selection.property ||
      !outcomes.has(outcome) || typeof stats.work !== "string" || !/^(0|[1-9][0-9]*)$/.test(stats.work) ||
      BigInt(stats.work) > BigInt(request.options.work_limit)) throw Error();
  return {status:outcome === "cutoff" ? "cutoff" : "checked",selection,outcome,stats,
    work_limit:request.options.work_limit, expectation:report.expectation, engine:report.engine};
}

self.onmessage = async ({data}) => {
  try {
    await init();
    const session = new WorkbenchSession();
    const result = summarize(data,JSON.parse(session.execute(JSON.stringify(data))));
    const hash = await crypto.subtle.digest("SHA-256",encoder.encode(data.source));
    result.source_sha256 = Array.from(new Uint8Array(hash), b=>b.toString(16).padStart(2,"0")).join("");
    self.postMessage(encoder.encode(JSON.stringify(result)).length <= 65536 ? result : {status:"output_limit"});
  } catch {
    self.postMessage({status:"execution_error"});
  }
};

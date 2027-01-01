// One public fixture, one local Worker, strictly ordered checks and independent replay.
import { workspaceSourceDigest } from "./rollback-workspace.js";
import { verifyLessonReplay } from "./rollback-coverage.js";

export async function checkExercise({source,digest,questions}, signal) {
  if (await workspaceSourceDigest(source) !== digest || signal.aborted) throw Error();
  let stopLoading;
  const interrupted = new Promise((_, reject) => {
    stopLoading = () => reject(signal.reason);
    signal.addEventListener("abort", stopLoading, {once:true});
  });
  const [{default: isEnvelope}, {default: isCheck}, {default: isReplay}] = await Promise.race([
    Promise.all([
      import("../../workbench/pkg/validate-worker-response.mjs"),
      import("../../workbench/validate-ordinary-check-reply.mjs"),
      import("../../workbench/validate-replay-reply.mjs"),
    ]),
    interrupted,
  ]).finally(() => signal.removeEventListener("abort", stopLoading));
  signal.throwIfAborted();
  const limit = "5000000";
  const worker = new Worker(new URL("../../workbench/pkg/engine-worker.js", import.meta.url),
    {type:"module"});
  let sequence = 0;
  function execute(request) {
    return new Promise((resolve,reject) => {
      signal.throwIfAborted();
      const id = String(++sequence);
      const stop = () => reject(Error("Interrupted"));
      signal.addEventListener("abort", stop, {once:true});
      worker.onerror = worker.onmessageerror = stop;
      worker.onmessage = ({data}) => {
        try {
          const message = JSON.parse(data);
          if (typeof message?.id === "string" &&
              (message.id !== id || (typeof message.revision === "string" && message.revision !== digest))) return;
          if (!isEnvelope(message)) return stop();
          if (message.type === "error") return stop();
          if (message.type !== "result" || message.id !== id || message.revision !== digest) return;
          const reply = JSON.parse(message.response);
          const validate = request.operation === "check" ? isCheck : isReplay;
          if (!validate(reply) || reply.ok !== true || reply.report.kind !== request.operation) return stop();
          signal.removeEventListener("abort",stop);
          resolve(reply.report);
        } catch { stop(); }
      };
      worker.postMessage(JSON.stringify({id,revision:digest,request:JSON.stringify(request)}));
    });
  }
  try {
    const rows = [];
    for (const [scenario,property,expected] of questions) {
      const report = await execute({operation:"check",source,scenario,property,options:{work_limit:limit}});
      if (report.selection.scenario !== scenario || report.selection.property !== property ||
          report.outcome !== expected || !["holds","found","violation"].includes(expected) ||
          ![report.stats.work,report.stats.states].every(v=>typeof v==="string" && /^[1-9][0-9]{0,6}$/.test(v)) ||
          Number(report.stats.work) > Number(limit)) throw Error();
      if (expected !== "holds") {
        const trace = report.trace;
        const {payload} = JSON.parse(trace);
        if (payload.source_sha256 !== digest || payload.scenario !== scenario || payload.property !== property ||
            !Array.isArray(report.witness?.steps)) throw Error();
        const request = {operation:"replay", source,trace,work_limit:limit};
        const replay = await execute(request);
        await verifyLessonReplay(request,replay);
        if (JSON.stringify(replay.witness) !== JSON.stringify(report.witness) ||
            JSON.stringify(replay.selection) !== JSON.stringify(report.selection)) throw Error();
      } else if (report.trace || report.witness) throw Error();
      rows.push(report);
    }
    return rows;
  } finally { worker.terminate(); }
}

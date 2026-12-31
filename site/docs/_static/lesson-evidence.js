// These exercises run behavioral checks on the full scenario. Require
// the same selection, source and allowance at each presentation boundary.
import { executeTool } from "../../workbench/webmcp.js";
import { lessonWitnessMatches, replayMatches } from "../../workbench/tool-evidence.js";
import { workspaceSourceDigest as digest } from "./rollback-workspace.js";

export function lessonResult(check, {scenario,property,work_limit}, identity) {
  const {result,trace,kind} = check.report;
  const work = result.evidence.stats.work;
  if (check.status !== "checked" || kind !== "verified_check" ||
      Object.hasOwn(check.report,"pin_sha256") || result.solver.reason === "pinned_configuration" ||
      result.evidence.generation === "pinned" ||
      result.selection.scenario !== scenario || result.selection.property !== property ||
      result.source_sha256 !== identity || result.work_limit !== work_limit ||
      result.solver.requested !== "auto" || result.solver.selected !== "exhaustive" ||
      result.evidence.kind !== "exhaustive" || typeof work !== "string" ||
      !/^(0|[1-9][0-9]*)$/.test(work) || BigInt(work) > BigInt(work_limit)) throw Error();
  if (["violation","found"].includes(result.verdict)) {
    if (!result.evidence.witness || typeof trace !== "string") throw Error();
  } else if (!["holds","unreachable"].includes(result.verdict) || trace !== null ||
             result.evidence.witness != null) throw Error();
  return result;
}

export async function replayLesson(source, report, signal, expectedWork) {
  const {result,trace} = report;
  const {work_limit,source_sha256} = result;
  const replay = await executeTool("replay",{source,trace,work_limit},signal);
  if (replay.status !== "valid_replay" || replay.source_sha256 !== source_sha256 ||
      replay.work_limit !== work_limit ||
      !replayMatches(replay.report,trace,source_sha256,await digest(trace),work_limit) ||
      (expectedWork !== undefined && replay.report.work !== expectedWork) ||
      !lessonWitnessMatches(trace,result,replay.report)) throw Error();
  const {model,scenario,property} = replay.report.selection;
  if (model !== result.selection.model || scenario !== result.selection.scenario ||
      property !== result.selection.property) throw Error();
  return replay.report.witness;
}

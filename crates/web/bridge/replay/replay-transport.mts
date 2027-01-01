import type {ReplayRequest} from "./replay-request.mjs";
import type {ReplayReply} from "./replay-reply.mjs";
import type {WireOperationMap} from "./wire-operation-map.mjs";
import {parseWireJson} from "./parse-wire-json.mjs";
import {replayPolicy} from "./replay-policy.mjs";
import isRequest from "./validate-replay-request.mjs";

type ShortenLoopReply = WireOperationMap["shorten_loop"]["reply"];
type ReplayDiagramReply = WireOperationMap["replay_diagram"]["reply"];

interface Engine {
  execute(request: string): string;
  presentation_sha256(): string | undefined;
}

function needsPresentation(request: ReplayRequest): boolean {
  switch (request.operation) {
    case "replay": return replayPolicy.replay.some(flag => request[flag] === true);
    case "replay_diagram": return replayPolicy.replay_diagram;
    case "shorten_loop": return replayPolicy.shorten_loop;
  }
}

function replayMatches(request: Extract<ReplayRequest, {operation:"replay"}>, reply: ReplayReply): boolean {
  if (!reply.ok) return true;
  const report = reply.report;
  if (("fairness" in report) !== (request.explain_fairness === true)) return false;
  return ("guards" in report) === (request.explain_fairness === true &&
    report.lasso !== null && request.guard_work_limit != null);
}

export async function replayReply(engine: Engine, request: ReplayRequest,
  digest: (raw: string) => Promise<string>): Promise<{
    raw: string;
    reply: ReplayReply | ReplayDiagramReply | ShortenLoopReply;
    presentationSha256: string | undefined;
  }> {
  if (!isRequest(request)) throw Error("Invalid replay request");
  const raw = engine.execute(JSON.stringify(request));
  const needsDigest = needsPresentation(request);
  const presentationSha256 = needsDigest ? engine.presentation_sha256() : undefined;
  const reply = parseWireJson(raw);
  switch (request.operation) {
    case "replay": {
      const {default:validate} = await import("./validate-replay-reply.mjs");
      if (!validate(reply) || !replayMatches(request,reply)) throw Error("Invalid replay reply");
      break;
    }
    case "replay_diagram": {
      const {default:validate} = await import("./validate-replay-diagram-reply.mjs");
      if (!validate(reply)) throw Error("Invalid replay diagram reply");
      break;
    }
    case "shorten_loop": {
      const {default:validate} = await import("./validate-shorten-loop-reply.mjs");
      if (!validate(reply)) throw Error("Invalid loop shortening reply");
      break;
    }
  }
  if (reply.ok && needsDigest && presentationSha256 !== await digest(raw)) {
    throw Error("Replay reply changed in transit");
  }
  return {raw, reply, presentationSha256};
}


type ShorteningReport = Extract<ShortenLoopReply, {ok: true}>["report"];
type ShorteningToolResult =
  | {status: ShorteningReport["outcome"]["status"]; report: ShorteningReport; source_sha256: string}
  | {status: "output_limit"};

/** Bind a digest-checked shortening report to its exact source and trace. */
export async function shorteningReceipt(
  raw: string,
  input: unknown,
  digest: (text: string) => Promise<string>,
  local: boolean,
): Promise<ShorteningToolResult> {
  if (!isRequest(input) || input.operation !== "shorten_loop") throw Error("Invalid shortening receipt request");
  const {source, trace, work_limit} = input;
  const reply = parseWireJson(raw);
  const {default: validate} = await import("./validate-shorten-loop-reply.mjs");
  if (!validate(reply) || !reply.ok) throw Error("Invalid shortening receipt");
  const {report} = reply;
  const source_sha256 = await digest(source);
  if (report.source_sha256 !== source_sha256 || report.trace_sha256 !== await digest(trace) ||
      report.work_limit !== work_limit || BigInt(report.work) > BigInt(work_limit)) {
    throw Error("Shortening receipt changed in transit");
  }
  const result = {status: report.outcome.status, report, source_sha256};
  return local || new TextEncoder().encode(JSON.stringify(result)).length <= 65536
    ? result
    : {status: "output_limit"};
}


type ReplayDiagramReport = Extract<ReplayDiagramReply, {ok: true}>["report"];

type DiagramResult =
  | {status: "replayed_diagram"; report: ReplayDiagramReport; source_sha256: string}
  | {status: "output_limit"};

type DiagramPresentation = (
  report: ReplayDiagramReport, sourceHash: string, traceHash: string, limit: string, detail?: string,
) => boolean;

/** Bind the displayed diagram to the validated request and original trace. */
export async function diagramReceipt(
  raw: string,
  input: unknown,
  digest: (text: string) => Promise<string>,
  matchesPresentation: DiagramPresentation,
): Promise<DiagramResult> {
  if (!isRequest(input) || input.operation !== "replay_diagram" || input.work_limit == null) {
    throw Error("Invalid diagram receipt request");
  }
  const {source, trace, work_limit, detail} = input;
  const reply = parseWireJson(raw);
  const {default: validate} = await import("./validate-replay-diagram-reply.mjs");
  if (!validate(reply) || !reply.ok) throw Error("Invalid replay diagram receipt");
  const {report} = reply;
  const source_sha256 = await digest(source);
  if (!matchesPresentation(report,source_sha256,await digest(trace),work_limit,detail)) {
    throw Error("Diagram receipt changed in transit");
  }
  const result = {status: "replayed_diagram" as const, report, source_sha256};
  return new TextEncoder().encode(JSON.stringify(result)).length <= 65536
    ? result
    : {status: "output_limit"};
}

import type {ReplayRequest} from "./replay-request.mjs";
import type {ReplayReply} from "./replay-reply.mjs";
import type {ReplayDiagramReply} from "./replay-diagram-reply.mjs";
import type {ShortenLoopReply} from "./shorten-loop-reply.mjs";
import {parseWireJson} from "./parse-wire-json.mjs";
import {replayPolicy} from "./replay-policy.mjs";
import isRequest from "./validate-replay-request.mjs";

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

import type {CheckRequest} from "./check-request.mjs";
import type {OrdinaryCheckReply} from "./ordinary-check-reply.mjs";
import type {VerifiedCheckReply} from "./verified-check-reply.mjs";
import {checkPolicy} from "./check-policy.mjs";
import {parseWireJson} from "./parse-wire-json.mjs";
import isRequest from "./validate-check-request.mjs";

interface Engine {
  execute(request: string): string;
  presentation_sha256(): string | undefined;
}

function needsPresentation(request: CheckRequest): boolean {
  switch (request.operation) {
    case "check": return checkPolicy.check.some(flag => request[flag] === true);
    case "check_verified": return checkPolicy.check_verified;
    case "check_pinned": return checkPolicy.check_pinned;
  }
}

function ordinaryMatches(request: Exclude<CheckRequest, {operation: "check_verified"}>,
  reply: OrdinaryCheckReply): boolean {
  if (!reply.ok) return true;
  const report = reply.report;
  if (request.operation === "check_pinned") return report.kind === "check";
  if (request.include_instance) {
    return report.kind === "check_artifacts_v1" && ("trace" in report) === (request.include_trace === true);
  }
  return report.kind === (request.include_trace ? "check_trace_v1" : "check");
}

export async function checkReply(engine: Engine, request: CheckRequest,
  digest: (raw: string) => Promise<string>): Promise<{
    raw: string;
    reply: OrdinaryCheckReply | VerifiedCheckReply;
    presentationSha256: string | undefined;
  }> {
  if (!isRequest(request)) throw Error("Invalid check request");
  const raw = engine.execute(JSON.stringify(request));
  const requiresPresentation = needsPresentation(request);
  const presentationSha256 = requiresPresentation ? engine.presentation_sha256() : undefined;
  const reply = parseWireJson(raw);
  if (request.operation === "check_verified") {
    const {default: isVerified} = await import("./validate-verified-check-reply.mjs");
    if (!isVerified(reply) || (reply.ok && ("pin_sha256" in reply.report) !== (request.instance !== undefined))) {
      throw Error("Invalid verified check reply");
    }
  } else {
    const {default: isOrdinary} = await import("./validate-ordinary-check-reply.mjs");
    if (!isOrdinary(reply) || !ordinaryMatches(request, reply)) {
      throw Error("Invalid ordinary check reply");
    }
  }
  if (reply.ok && requiresPresentation && presentationSha256 !== await digest(raw)) {
    throw Error("Check reply changed in transit");
  }
  return {raw, reply, presentationSha256};
}

export async function readOrdinaryAttachment(raw: string, request: unknown) {
  if (!isRequest(request) || request.operation !== "check" || !needsPresentation(request)) {
    throw Error("Invalid ordinary attachment request");
  }
  const reply = parseWireJson(raw);
  const {default: isOrdinary} = await import("./validate-ordinary-check-reply.mjs");
  if (!isOrdinary(reply) || !reply.ok || !ordinaryMatches(request, reply) || reply.report.kind === "check") {
    throw Error("Invalid ordinary attachment receipt");
  }
  return reply.report;
}

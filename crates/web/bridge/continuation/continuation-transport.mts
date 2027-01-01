import type {ContinuationRequest} from "./continuation-request.mjs";
import type {ContinuationReply} from "./continuation-reply.mjs";
import {continuationPresentation} from "./continuation-policy.mjs";
import {parseWireJson} from "./parse-wire-json.mjs";
import isRequest from "./validate-continuation-request.mjs";

interface Engine {
  execute(request: string): string;
  presentation_sha256(): string | undefined;
}

export async function continuationReply(engine: Engine, request: ContinuationRequest,
  digest: (raw: string) => Promise<string>): Promise<{
    raw: string;
    reply: ContinuationReply;
    presentationSha256: string | undefined;
  }> {
  if (!isRequest(request)) throw Error("Invalid continuation request");
  const command = request.command.kind;
  const raw = engine.execute(JSON.stringify(request));
  const presentationSha256 = continuationPresentation ? engine.presentation_sha256() : undefined;
  const reply = parseWireJson(raw);
  const {default: validate} = await import("./validate-continuation-reply.mjs");
  if (!validate(reply)) throw Error("Invalid continuation reply");
  if (reply.ok) {
    const expected = command === "choices" ? "continuation_choices" : "continuation_check";
    if (reply.report.kind !== expected) throw Error("Continuation reply does not match the command");
    if (continuationPresentation && presentationSha256 !== await digest(raw)) {
      throw Error("Continuation reply changed in transit");
    }
  }
  return {raw, reply, presentationSha256};
}

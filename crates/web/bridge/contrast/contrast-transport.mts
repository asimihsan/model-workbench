import type {ContrastRequest} from "./contrast-request.mjs";
import type {ContrastReply} from "./contrast-reply.mjs";
import {contrastPresentation} from "./contrast-policy.mjs";
import {parseWireJson} from "./parse-wire-json.mjs";
import isRequest from "./validate-contrast-request.mjs";

interface Engine {
  execute(request: string): string;
  presentation_sha256(): string | undefined;
}

export async function contrastReply(engine: Engine, request: ContrastRequest,
  digest: (raw: string) => Promise<string>): Promise<{
    raw: string;
    reply: ContrastReply;
    presentationSha256: string | undefined;
  }> {
  if (!isRequest(request)) throw Error("Invalid contrast request");
  const raw = engine.execute(JSON.stringify(request));
  const presentationSha256 = contrastPresentation ? engine.presentation_sha256() : undefined;
  const reply = parseWireJson(raw);
  const {default: validate} = await import("./validate-contrast-reply.mjs");
  if (!validate(reply)) throw Error("Invalid contrast reply");
  if (reply.ok && contrastPresentation && presentationSha256 !== await digest(raw)) {
    throw Error("Contrast reply changed in transit");
  }
  return {raw, reply, presentationSha256};
}

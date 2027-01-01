import type {ReductionRequest} from "./reduction-request.mjs";
import type {ReductionPlanReply} from "./reduction-plan-reply.mjs";
import type {ReducedCheckReply} from "./reduced-check-reply.mjs";
import {reductionPolicy} from "./reduction-policy.mjs";
import {parseWireJson} from "./parse-wire-json.mjs";
import isRequest from "./validate-reduction-request.mjs";

interface Engine {
  execute(request: string): string;
  presentation_sha256(): string | undefined;
}

const validators = {
  inspect_reduction: () => import("./validate-reduction-plan-reply.mjs"),
  check_reduced_safety: () => import("./validate-reduced-check-reply.mjs"),
} satisfies Record<ReductionRequest["operation"], () => Promise<unknown>>;

type ReductionReply = ReductionPlanReply | ReducedCheckReply;

export async function reductionReply(engine: Engine, request: ReductionRequest,
  digest: (raw: string) => Promise<string>): Promise<{
    raw: string;
    reply: ReductionReply;
    presentationSha256: string | undefined;
  }> {
  if (!isRequest(request)) throw Error("Invalid reduction request");
  const operation = request.operation;
  const raw = engine.execute(JSON.stringify(request));
  const requiresPresentation = reductionPolicy[operation];
  const presentationSha256 = requiresPresentation ? engine.presentation_sha256() : undefined;
  const reply = parseWireJson(raw);
  const {default: validate} = await validators[operation]();
  if (!validate(reply)) throw Error("Invalid reduction reply");
  if (reply.ok && requiresPresentation && presentationSha256 !== await digest(raw)) {
    throw Error("Reduction reply changed in transit");
  }
  return {raw, reply, presentationSha256};
}

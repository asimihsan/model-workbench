import type {ObservationRequest} from "./observation-request.mjs";
import type {InvariantCoverageReply} from "./invariant-coverage-reply.mjs";
import type {PendingCoverageReply} from "./pending-coverage-reply.mjs";
import type {PropertyInfluenceReply} from "./property-influence-reply.mjs";
import {observationPolicy} from "./observation-policy.mjs";
import {parseWireJson} from "./parse-wire-json.mjs";
import isRequest from "./validate-observation-request.mjs";

interface Engine {
  execute(request: string): string;
  presentation_sha256(): string | undefined;
}

const validators = {
  invariant_coverage: () => import("./validate-invariant-coverage-reply.mjs"),
  pending_coverage: () => import("./validate-pending-coverage-reply.mjs"),
  inspect_property: () => import("./validate-property-influence-reply.mjs"),
} satisfies Record<ObservationRequest["operation"], () => Promise<unknown>>;

type ObservationReply = InvariantCoverageReply | PendingCoverageReply | PropertyInfluenceReply;

export async function observationReply(engine: Engine, request: ObservationRequest,
  digest: (raw: string) => Promise<string>): Promise<{
    raw: string;
    reply: ObservationReply;
    presentationSha256: string | undefined;
  }> {
  if (!isRequest(request)) throw Error("Invalid observation request");
  const operation = request.operation;
  const raw = engine.execute(JSON.stringify(request));
  const requiresPresentation = observationPolicy[operation];
  const presentationSha256 = requiresPresentation ? engine.presentation_sha256() : undefined;
  const reply = parseWireJson(raw);
  const {default: validate} = await validators[operation]();
  if (!validate(reply)) throw Error("Invalid observation reply");
  if (reply.ok && requiresPresentation && presentationSha256 !== await digest(raw)) {
    throw Error("Observation reply changed in transit");
  }
  return {raw, reply, presentationSha256};
}

import type {FairnessRequest} from "./fairness-request.mjs";
import type {FairnessComparisonReply} from "./fairness-comparison-reply.mjs";
import type {FairnessInspectionReply} from "./fairness-inspection-reply.mjs";
import type {FairnessRelaxationReply} from "./fairness-relaxation-reply.mjs";
import {fairnessPolicy} from "./fairness-policy.mjs";
import {parseWireJson} from "./parse-wire-json.mjs";
import isRequest from "./validate-fairness-request.mjs";

interface Engine {
  execute(request: string): string;
  presentation_sha256(): string | undefined;
}

const validators = {
  compare_fairness: () => import("./validate-fairness-comparison-reply.mjs"),
  inspect_fairness: () => import("./validate-fairness-inspection-reply.mjs"),
  relax_fairness: () => import("./validate-fairness-relaxation-reply.mjs"),
} satisfies Record<FairnessRequest["operation"], () => Promise<unknown>>;

type FairnessReply = FairnessComparisonReply | FairnessInspectionReply | FairnessRelaxationReply;

export async function fairnessReply(engine: Engine, request: FairnessRequest,
  digest: (raw: string) => Promise<string>): Promise<{
    raw: string;
    reply: FairnessReply;
    presentationSha256: string | undefined;
  }> {
  if (!isRequest(request)) throw Error("Invalid fairness request");
  const operation = request.operation;
  const raw = engine.execute(JSON.stringify(request));
  const requiresPresentation = fairnessPolicy[operation];
  const presentationSha256 = requiresPresentation ? engine.presentation_sha256() : undefined;
  const reply = parseWireJson(raw);
  const {default: validate} = await validators[operation]();
  if (!validate(reply)) throw Error("Invalid fairness reply");
  if (reply.ok && requiresPresentation && presentationSha256 !== await digest(raw)) {
    throw Error("Fairness reply changed in transit");
  }
  return {raw, reply, presentationSha256};
}

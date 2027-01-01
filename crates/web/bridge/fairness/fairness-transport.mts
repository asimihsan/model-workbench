import type {FairnessRequest} from "./fairness-request.mjs";
import type {WireOperationMap} from "./wire-operation-map.mjs";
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

type ComparisonReply = WireOperationMap["compare_fairness"]["reply"];
type FairnessReply = ComparisonReply | FairnessInspectionReply | FairnessRelaxationReply;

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

type ComparisonReport = Extract<ComparisonReply, {ok: true}>["report"];
type ComparisonResult =
  | {status: "compared" | "incomplete"; report: ComparisonReport; source_sha256: string}
  | {status: "output_limit"};

export async function comparisonReceipt(
  raw: string,
  request: unknown,
  digest: (text: string) => Promise<string>,
): Promise<ComparisonResult> {
  if (!isRequest(request) || request.operation !== "compare_fairness") {
    throw Error("Invalid fairness comparison request");
  }
  const parsed = parseWireJson(raw);
  const {default: validate} = await validators.compare_fairness();
  if (!validate(parsed) || !parsed.ok) throw Error("Invalid fairness comparison receipt");

  const {report} = parsed;
  const {source_sha256, request: input, rows, summary} = report.comparison;
  const ranked = request.coordinates !== undefined;
  const pin = request.instance === undefined ? null : await digest(request.instance);
  const samePoint = (point: number[] | undefined, index: number) =>
    JSON.stringify(point) === JSON.stringify(request.coordinates?.[index]);
  if (summary === null || source_sha256 !== await digest(request.source) ||
      report.pin_sha256 !== pin || input.instance_requested !== (pin !== null) ||
      input.mode !== (ranked ? "settings" : "scenarios") ||
      input.order !== (ranked ? "caller_coordinates" : null) ||
      input.universe !== (ranked ? "listed" : null) || input.property !== request.property ||
      input.reuse_graph !== (request.reuse_graph ?? true) || input.work_limit !== request.work_limit ||
      rows.length !== request.scenarios.length || input.scenarios.length !== rows.length ||
      !request.scenarios.every((scenario, index) => {
        const operand = input.scenarios[index];
        const row = rows[index];
        return operand?.scenario === scenario && operand.ordinal === index &&
          row?.scenario === scenario && row.ordinal === index &&
          samePoint(operand.coordinates, index) && samePoint(row.setting?.coordinates, index);
      })) {
    throw Error("Fairness comparison receipt changed in transit");
  }
  const result: ComparisonResult = {
    status: summary.comparison === "complete" && summary.evidence === "complete" ? "compared" : "incomplete",
    report,
    source_sha256,
  };
  return new TextEncoder().encode(JSON.stringify(result)).length <= 65536
    ? result
    : {status: "output_limit"};
}

import type {ObservationRequest} from "./observation-request.mjs";
import type {WireOperationMap} from "./wire-operation-map.mjs";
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

type CoverageReply = WireOperationMap["invariant_coverage" | "pending_coverage"]["reply"];
type ObservationReply = CoverageReply | PropertyInfluenceReply;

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


type CoverageReport = Extract<CoverageReply, {ok: true}>["report"];
type CoverageToolResult =
  | {status: "cutoff" | "checked"; report: CoverageReport; source_sha256: string}
  | {status: "output_limit"};

export async function coverageReceipt(
  raw: string,
  input: unknown,
  digest: (text: string) => Promise<string>,
): Promise<CoverageToolResult> {
  if (!isRequest(input) || input.operation === "inspect_property") throw Error("Invalid coverage request");
  const {operation, source, scenario, property, work_limit} = input;
  const parsed = parseWireJson(raw);
  const {default: validate} = await validators[operation]();
  if (!validate(parsed) || !parsed.ok) throw Error("Invalid coverage receipt");
  const {report} = parsed;
  const source_sha256 = await digest(source);
  if (report.source_sha256 !== source_sha256 || report.scenario !== scenario ||
      report.property !== property || report.work_limit !== work_limit ||
      BigInt(report.work) > BigInt(work_limit) || BigInt(report.states) > 18446744073709551615n ||
      (report.states !== "0" && report.work === "0") ||
      (report.states === "0" && report.verdict === "violation")) {
    throw Error("Coverage receipt changed in transit");
  }

  const complete = report.verdict === "holds" && report.states !== "0";
  if (report.kind === "pending_coverage_v1") {
    if ((report.exhaustive && !complete) || (report.states === "0" && report.verdict !== "cutoff")) {
      throw Error("Inconsistent pending coverage");
    }
  } else if (!complete && (report.actions.exhaustive ||
      (report.branches.status === "observed" && report.branches.exhaustive))) {
    throw Error("Inconsistent invariant coverage");
  }

  const result: CoverageToolResult = {
    status: report.verdict === "cutoff" ? "cutoff" : "checked",
    report,
    source_sha256,
  };
  return new TextEncoder().encode(JSON.stringify(result)).length <= 65536
    ? result
    : {status: "output_limit"};
}

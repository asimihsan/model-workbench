import type {ReductionRequest} from "./reduction-request.mjs";
import type {WireOperationMap} from "./wire-operation-map.mjs";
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

type PlanReply = WireOperationMap["inspect_reduction"]["reply"];
type ReducedCheckReply = WireOperationMap["check_reduced_safety"]["reply"];
type ReductionReply = PlanReply | ReducedCheckReply;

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

type PlanReport = Extract<PlanReply, {ok: true}>["report"];
type ReducedReport = Extract<ReducedCheckReply, {ok: true}>["report"];
type ReducedCheck = Extract<ReducedReport["report"]["check"], {status: "checked"}>;
type ReductionResult =
  | {status: PlanReport["decision"]["status"]; report: PlanReport; source_sha256: string}
  | {status: ReducedCheck["result"]["verdict"]["kind"]; report: ReducedReport; source_sha256: string}
  | {status: "output_limit"};

function verifyPlan(report: PlanReport): void {
  const {decision, work, request} = report;
  const charge = BigInt(work);
  const limit = BigInt(request.work_limit);
  if (charge > limit) throw Error("Reduction plan exceeded its work allowance");
  switch (decision.status) {
    case "ready": {
      const names = [...decision.required_state, ...decision.omitted_state];
      if (work === "0" || request.analysis_work_limit === "0" ||
          new Set(names).size !== names.length || names.some(name => !name)) {
        throw Error("Invalid reduction partition");
      }
      break;
    }
    case "cutoff":
      if (decision.phase === "dependency_analysis" && request.analysis_work_limit !== undefined &&
          (charge <= BigInt(request.analysis_work_limit) || charge >= limit)) {
        throw Error("Inconsistent reduction cutoff");
      }
      break;
    case "error": {
      const {span} = decision.diagnostic;
      if (span && (BigInt(span.end) > 18446744073709551615n || BigInt(span.start) > BigInt(span.end))) {
        throw Error("Invalid reduction diagnostic span");
      }
      break;
    }
  }
}

export async function reductionReceipt(
  raw: string,
  request: unknown,
  digest: (text: string) => Promise<string>,
  sameJson: (left: unknown, right: unknown) => boolean,
  verifyReduced: (raw: string) => Promise<boolean>,
): Promise<ReductionResult> {
  if (!isRequest(request)) throw Error("Invalid reduction request");
  const parsed = parseWireJson(raw);
  const source_sha256 = await digest(request.source);
  let result: ReductionResult;
  if (request.operation === "inspect_reduction") {
    const {default: validate} = await validators.inspect_reduction();
    if (!validate(parsed) || !parsed.ok) throw Error("Invalid reduction plan receipt");
    const {report} = parsed;
    if (report.source_sha256 !== source_sha256 || !sameJson(request.request, report.request)) {
      throw Error("Reduction plan receipt changed in transit");
    }
    verifyPlan(report);
    result = {status: report.decision.status, report, source_sha256};
  } else {
    const {default: validate} = await validators.check_reduced_safety();
    if (!validate(parsed) || !parsed.ok) throw Error("Invalid reduced check receipt");
    const {report} = parsed;
    const expected = {
      ...request.request,
      trace_requested: true,
      ...(request.request.classes.length ? {binding_strategy: "membership"} : {}),
    };
    const {check} = report.report;
    if (report.report.source_sha256 !== source_sha256 || !sameJson(expected, report.report.request) ||
        check.status !== "checked" || !await verifyReduced(raw)) {
      throw Error("Reduced check receipt changed in transit");
    }
    result = {status: check.result.verdict.kind, report, source_sha256};
  }
  return new TextEncoder().encode(JSON.stringify(result)).length <= 65536
    ? result
    : {status: "output_limit"};
}

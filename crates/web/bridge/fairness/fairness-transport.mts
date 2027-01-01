import type {FairnessRequest} from "./fairness-request.mjs";
import type {WireOperationMap} from "./wire-operation-map.mjs";
import type {FairnessInspectionReply} from "./fairness-inspection-reply.mjs";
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
type RelaxationReply = WireOperationMap["relax_fairness"]["reply"];
type FairnessReply = ComparisonReply | FairnessInspectionReply | RelaxationReply;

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

type RelaxationReport = Extract<RelaxationReply, {ok: true}>["report"];
type Relaxation = RelaxationReport["relaxation"];
type Digest = (text: string) => Promise<string>;
type EqualJson = (left: unknown, right: unknown) => boolean;
type RelaxationResult =
  | {status: "compared" | "incomplete"; report: RelaxationReport; source_sha256: string}
  | {status: "output_limit"};

// The engine validates the full contract before issuing the worker receipt.
// Bind it to this call and recompute both completion flags before presenting it.
function units(value: string): bigint {
  if (typeof value !== "string" || !/^(0|[1-9][0-9]{0,19})$/.test(value)) throw Error();
  return BigInt(value);
}

function checkRows(receipt: Relaxation): "compared" | "incomplete" {
  if (!Array.isArray(receipt.rules) || !Array.isArray(receipt.rows) ||
      receipt.rules.length >= 64 || receipt.rows.length > 64) throw Error();
  const edits: [Relaxation["rows"][number]["edit"]["operation"], string | undefined][] = [["baseline", undefined]];
  const labels = new Set<string>();
  const sources = new Set<string>();
  const traces = new Set<string>();
  for (const {label,strength} of receipt.rules) {
    if (typeof label !== "string" || !label || labels.has(label)) throw Error();
    labels.add(label);
    if (strength === "strong") edits.push(["weaken",label]);
    else if (strength !== "weak") throw Error();
    edits.push(["drop",label]);
  }
  if (edits.length !== receipt.rows.length) throw Error();
  let amount = units(receipt.work_limit), checked = 0n, verified = 0n;
  let comparison = "complete", evidence = "complete";
  for (const [i,row] of receipt.rows.entries()) {
    const {ordinal,edit,assessment} = row;
    const work = units(row.work);
    const expected = edits[i];
    const label = edit.operation === "baseline" ? undefined : edit.label;
    if (!expected || ordinal !== i || edit.operation !== expected[0] ||
        label !== expected[1] || work > amount) throw Error("Incorrect fairness edit order");
    if (comparison === "partial" || amount === 0n) {
      if (assessment.status !== "unstarted" || work !== 0n) throw Error();
      comparison = "partial";
      continue;
    }
    checked += work;
    amount -= work;
    if (assessment.status === "failed") {
      comparison = "partial";
      continue;
    }
    if (assessment.status !== "checked" || !/^[0-9a-f]{64}$/.test(assessment.source_sha256) ||
        (i === 0) !== (assessment.source_sha256 === receipt.source_sha256)) throw Error();
    if (sources.has(assessment.source_sha256)) throw Error();
    sources.add(assessment.source_sha256);
    const result = assessment.result;
    if (result.verdict !== "cutoff" && !work) throw Error("Uncharged fairness verdict");
    if (result.verdict === "cutoff") comparison = "partial";
    else if (result.verdict === "violation") {
      const {replay} = result;
      if (replay.status === "verified") {
        const cost = units(replay.verified_work);
        if (!cost || cost > amount || !/^[0-9a-f]{64}$/.test(replay.trace_sha256)) throw Error();
        if (traces.has(replay.trace_sha256)) throw Error();
        traces.add(replay.trace_sha256);
        amount -= cost;
        verified += cost;
      } else {
        if (replay.status !== (amount ? "failed" : "unstarted")) throw Error();
        evidence = "partial";
        amount = 0n;
      }
    }
  }
  if (comparison !== receipt.comparison || evidence !== receipt.evidence ||
      units(receipt.remaining) !== amount || units(receipt.check_work) !== checked ||
      units(receipt.verified_replay_work) !== verified) throw Error();
  return comparison === "complete" && evidence === "complete" ? "compared" : "incomplete";
}

function object(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function artifactPayload(text: string): Record<string, unknown> {
  const envelope: unknown = JSON.parse(text);
  if (!object(envelope) || !object(envelope["payload"])) throw Error("Invalid fairness evidence envelope");
  return envelope["payload"];
}

async function verifySelection(
  report: RelaxationReport,
  ordinal: number | undefined,
  digest: Digest,
  sameJson: EqualJson,
): Promise<void> {
  const selected = report.selected_evidence;
  if (ordinal === undefined) {
    if (selected !== undefined) throw Error("Unexpected fairness evidence");
    return;
  }
  if (selected?.ordinal !== ordinal) throw Error("Incorrect fairness evidence ordinal");
  const row = report.relaxation.rows[ordinal];
  const assessment = row?.assessment;
  const result = assessment?.status === "checked" ? assessment.result : undefined;
  const {artifact} = selected;
  let expected: typeof artifact.status;
  if (!row) expected = "missing_row";
  else if (assessment?.status !== "checked" || !result || result.verdict === "cutoff") expected = "unresolved";
  else if (result.verdict === "holds") expected = "no_violation";
  else if (result.replay.status !== "verified") expected = "replay_unavailable";
  else if (artifact.status === "size_limit") expected = "size_limit";
  else {
    const {source_sha256} = assessment;
    const {replay} = result;
    if (artifact.status !== "pair" || !artifact.source || !artifact.trace ||
        /[\uD800-\uDFFF]/u.test(artifact.source) || /[\uD800-\uDFFF]/u.test(artifact.trace) ||
        await digest(artifact.source) !== source_sha256 ||
        await digest(artifact.trace) !== replay.trace_sha256) throw Error("Invalid fairness evidence pair");
    const payload = artifactPayload(artifact.trace);
    if (payload["source_sha256"] !== source_sha256 || payload["scenario"] !== report.relaxation.scenario ||
        payload["property"] !== report.relaxation.property || !Array.isArray(payload["bindings"]) ||
        !sameJson(payload["bindings"], report.relaxation.instance.bindings)) throw Error("Fairness evidence changed in transit");
    return;
  }
  if (artifact.status !== expected) throw Error("Incorrect fairness evidence status");
}

export async function relaxationReceipt(
  raw: string,
  request: unknown,
  digest: Digest,
  sameJson: EqualJson,
): Promise<RelaxationResult> {
  if (!isRequest(request) || request.operation !== "relax_fairness") {
    throw Error("Invalid fairness relaxation request");
  }
  const parsed = parseWireJson(raw);
  const {default: validate} = await validators.relax_fairness();
  if (!validate(parsed) || !parsed.ok) throw Error("Invalid fairness relaxation receipt");
  const {report} = parsed;
  const receipt = report.relaxation;
  const pin = request.instance === undefined ? null : await digest(request.instance);
  if (receipt.source_sha256 !== await digest(request.source) || receipt.pin_sha256 !== pin ||
      receipt.scenario !== request.scenario || receipt.property !== request.property ||
      receipt.work_limit !== request.work_limit || receipt.inspection_limit !== "5000000" ||
      units(receipt.inspection_work) > 5000000n || receipt.combinations_tested !== false) throw Error();
  if (request.instance !== undefined) {
    const supplied = artifactPayload(request.instance);
    if (supplied["source_sha256"] !== receipt.source_sha256 ||
        !sameJson(supplied["instance"],receipt.instance)) throw Error();
  }
  const result: RelaxationResult = {status: checkRows(receipt), report, source_sha256: receipt.source_sha256};
  await verifySelection(report,request.evidence_row,digest,sameJson);
  return new TextEncoder().encode(JSON.stringify(result)).length <= 65536 ? result : {status:"output_limit"};
}

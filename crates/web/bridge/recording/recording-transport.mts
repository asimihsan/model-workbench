import type {RecordingRequest} from "./recording-request.mjs";
import type {WireOperationMap} from "./wire-operation-map.mjs";
import type {RecordingResponseReply} from "./recording-response-reply.mjs";
import type {RecordingContinuationReply} from "./recording-continuation-reply.mjs";
import {recordingPolicy} from "./recording-policy.mjs";
import {parseWireJson} from "./parse-wire-json.mjs";
import isRequest from "./validate-recording-request.mjs";

interface Engine {
  execute(request: string): string;
  presentation_sha256(): string | undefined;
}

const validators = {
  check_recording: () => import("./validate-recording-check-reply.mjs"),
  recording_response: () => import("./validate-recording-response-reply.mjs"),
  recording_continuation: () => import("./validate-recording-continuation-reply.mjs"),
} satisfies Record<RecordingRequest["operation"], () => Promise<unknown>>;

const checkSchemas = {
  observation:"model-workbench/recording-check/v1",
  operation:"model-workbench/operation-recording-check/v1",
} as const;

type RecordingCheckReply = WireOperationMap["check_recording"]["reply"];
type RecordingReply = RecordingCheckReply | RecordingResponseReply | RecordingContinuationReply;

export async function recordingReply(engine: Engine, request: RecordingRequest,
  digest: (raw: string) => Promise<string>): Promise<{
    raw: string;
    reply: RecordingReply;
    presentationSha256: string | undefined;
  }> {
  if (!isRequest(request)) throw Error("Invalid recording request");
  const operation = request.operation;
  const raw = engine.execute(JSON.stringify(request));
  const requiresPresentation = recordingPolicy[operation];
  const presentationSha256 = requiresPresentation ? engine.presentation_sha256() : undefined;
  const reply = parseWireJson(raw);
  const {default: validate} = await validators[operation]();
  if (!validate(reply)) throw Error("Invalid recording reply");
  if (reply.ok) {
    if (operation === "check_recording" &&
        (!("schema" in reply.report) || reply.report.schema !== checkSchemas[request.mapping_kind])) {
      throw Error("Recording check reply does not match the mapping kind");
    }
    if (requiresPresentation && presentationSha256 !== await digest(raw)) {
      throw Error("Recording reply changed in transit");
    }
  }
  return {raw, reply, presentationSha256};
}


type CheckedReport = Extract<RecordingCheckReply, {ok: true}>["report"];
type RecordingToolResult =
  | {status: CheckedReport["result"]["status"]; report: CheckedReport; source_sha256: string}
  | {status: "output_limit"};

/** Project a checked receipt's exact, digest-checked JSON bytes for the page. */
export async function recordingReceipt(
  raw: string,
  input: unknown,
  digest: (text: string) => Promise<string>,
): Promise<RecordingToolResult> {
  if (!isRequest(input) || input.operation !== "check_recording" || input.work_limit === undefined) {
    throw Error("Invalid recording receipt request");
  }
  const {source, scenario, mapping_kind, mapping, recording, work_limit} = input;
  const reply = parseWireJson(raw);
  const {default: validate} = await validators.check_recording();
  if (!validate(reply) || !reply.ok) throw Error("Invalid recording check receipt");
  const {report} = reply;
  const source_sha256 = await digest(source);
  if (report.schema !== checkSchemas[mapping_kind] ||
      report.source_sha256 !== source_sha256 || report.scenario !== scenario ||
      report.work_limit !== work_limit || BigInt(report.work) > BigInt(work_limit) ||
      report.mapping_sha256 !== await digest(mapping) ||
      report.recording_sha256 !== await digest(recording)) {
    throw Error("Recording check receipt changed in transit");
  }
  const result = {status: report.result.status, report, source_sha256};
  return new TextEncoder().encode(JSON.stringify(result)).length <= 65536
    ? result
    : {status: "output_limit"};
}

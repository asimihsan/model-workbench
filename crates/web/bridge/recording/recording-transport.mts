import type {RecordingRequest} from "./recording-request.mjs";
import type {RecordingCheckReply} from "./recording-check-reply.mjs";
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

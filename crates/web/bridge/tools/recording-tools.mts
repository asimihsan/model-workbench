import type {RecordingRequest} from "./recording-request.mjs";
import {inputSchema as checkRecordingInputSchema, textLimits as checkLimits} from "./check-recording-registration.mjs";
import {inputSchema as recordingResponseInputSchema, textLimits as responseLimits} from "./recording-response-registration.mjs";
import {inputSchema as recordingContinuationInputSchema, textLimits as continuationLimits} from "./recording-continuation-registration.mjs";
import {compactJson, ownFields, validTextFields} from "./tool-input.mjs";
import isCheck from "./validate-check-recording-tool.mjs";
import isResponse from "./validate-recording-response-tool.mjs";
import isContinuation from "./validate-recording-continuation-tool.mjs";
import isRecording from "./validate-recording-request-tool.mjs";

export {checkRecordingInputSchema, recordingResponseInputSchema, recordingContinuationInputSchema};

export function checkRecordingRequest(value: unknown): RecordingRequest | undefined {
  const input = ownFields(value,checkRecordingInputSchema.properties);
  if (!input || !isCheck(input) || !validTextFields(input,checkLimits)) return;
  return {operation:"check_recording",...input};
}

export function recordingResponseRequest(value: unknown): RecordingRequest | undefined {
  const input = ownFields(value,recordingResponseInputSchema.properties);
  if (!input || !isResponse(input) || !validTextFields(input,responseLimits)) return;
  const request = {...input,operation:"recording_response",grounding:compactJson(input.grounding)};
  return isRecording(request) ? request : undefined;
}

export function recordingContinuationRequest(value: unknown): RecordingRequest | undefined {
  const input = ownFields(value,recordingContinuationInputSchema.properties);
  if (!input || !isContinuation(input) || !validTextFields(input,continuationLimits)) return;
  const request = {...input,operation:"recording_continuation",grounding:compactJson(input.grounding)};
  return isRecording(request) ? request : undefined;
}

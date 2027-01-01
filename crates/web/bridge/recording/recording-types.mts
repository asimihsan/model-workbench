import type {RecordingRequest} from "./recording-request.mjs";
import type {RecordingCheckReply} from "./recording-check-reply.mjs";
import type {RecordingResponseReply} from "./recording-response-reply.mjs";
import type {RecordingContinuationReply} from "./recording-continuation-reply.mjs";

const valid: RecordingRequest = {operation:"recording_response",source:"m",recording_report:"{}",
  property:"P",grounding:[],work_limit:"0"};
// @ts-expect-error Grounding contains typed bindings.
const untyped: RecordingRequest = {...valid,grounding:[1]};
// @ts-expect-error A recording continuation requires a trigger.
const incomplete: RecordingRequest = {...valid,operation:"recording_continuation"};
declare const report: Extract<RecordingCheckReply,{ok:true}>;
declare const observed: Extract<RecordingResponseReply,{ok:true}>;
// @ts-expect-error A source-bound check does not answer an observation request.
const wrongReport: RecordingResponseReply = report;
// @ts-expect-error Recording response evidence is not a continuation.
const wrongOutcome: RecordingContinuationReply = observed;

import assert from "node:assert/strict";
import test from "node:test";

import {
  checkRecordingInputSchema, checkRecordingRequest, recordingResponseInputSchema, recordingResponseRequest,
  recordingContinuationInputSchema, recordingContinuationRequest,
} from "./recording-tools.mjs";
import type {CheckRecordingToolArguments} from "./check-recording-tool-arguments.mjs";
import type {RecordingResponseToolArguments} from "./recording-response-tool-arguments.mjs";

const source = " m\n";
const checked = {source,scenario:"A",work_limit:"5000000",mapping_kind:"operation",
  mapping:' { "map": "é" }\n',recording:' { "steps": [] }\n'} satisfies CheckRecordingToolArguments;
const observed = {source,property:"P",work_limit:"0",recording_report:' { "check": "🙂" }\n',grounding:"[]"} satisfies RecordingResponseToolArguments;

test("recording registrations obtain bounded artifacts and triggers from Rust", () => {
  const schema = checkRecordingInputSchema.properties;
  assert.deepEqual(schema.mapping_kind.enum,["observation","operation"]);
  assert.equal(schema.mapping.maxLength,65536);
  assert.equal(schema.recording.maxLength,262144);
  assert.equal(recordingResponseInputSchema.properties.recording_report.maxLength,16777216);
  assert.equal(recordingResponseInputSchema.properties.grounding.minLength,2);
  assert.equal(recordingContinuationInputSchema.properties.trigger.minimum,0);
  assert.equal(recordingContinuationInputSchema.properties.trigger.maximum,256);
});

test("recording keeps raw artifacts and exact parsed binding order", () => {
  assert.deepEqual(checkRecordingRequest(checked),{operation:"check_recording",...checked});
  const bindings = [{value:{kind:"atom",value:{sort:"S",name:"quote\" 🙂 \\ud800"}},name:"z"},
    {name:"a",value:{kind:"nat",value:4294967295}}];
  assert.deepEqual(recordingResponseRequest({...observed,grounding:JSON.stringify(bindings)}),
    {...observed,operation:"recording_response",grounding:bindings});
  for (const trigger of [0,256]) {
    assert.deepEqual(recordingContinuationRequest({...observed,trigger}),
      {...observed,operation:"recording_continuation",grounding:[],trigger});
  }
});

test("recording admission rejects malformed mapping and ambiguous or lossy grounding", () => {
  for (const change of [{mapping:"é".repeat(32769)},{recording:"🙂".repeat(65537)},
    {mapping_kind:"external"},{work_limit:null},{work_limit:"5000001"}]) {
    assert.equal(checkRecordingRequest({...checked,...change}),undefined);
  }
  for (const grounding of [[],null,"[] ","[1]",
    '[{"name":"a","value":{"kind":"nat","value":4294967296}}]',
    '[{"name":"a","value":{"kind":"bool","value":true},"name":"z"}]',
    String.raw`[{"name":"a","value":{"kind":"atom","value":{"sort":"A","name":"\ud800"}}}]`]) {
    assert.equal(recordingResponseRequest({...observed,grounding}),undefined);
  }
  for (const trigger of [-1,257,"0",undefined]) {
    assert.equal(recordingContinuationRequest({...observed,trigger}),undefined);
  }
});

import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import test from "node:test";

import {recordingReply} from "./recording-transport.mjs";
import type {RecordingRequest} from "./recording-request.mjs";
import type {WireOperationMap} from "./wire-operation-map.mjs";

type Operation = RecordingRequest["operation"];
type Request<Op extends Operation> = Extract<RecordingRequest, {operation: Op}>;
type Reply<Op extends Operation> = WireOperationMap[Op]["reply"];
type EvidenceOperation = "recording_response" | "recording_continuation";
type EvidenceCase = {[Op in EvidenceOperation]: [Request<Op>, Reply<Op>, RecordingRequest]}[EvidenceOperation];
type TestEngine = Parameters<typeof recordingReply>[0] & {sent: unknown};

const check = {operation:"check_recording",source:"m",scenario:"A",mapping_kind:"observation",
  mapping:" { \"map\": true }\n",recording:" { \"events\": [] }\n",work_limit:"1"} satisfies RecordingRequest;
const response = {operation:"recording_response",source:"m",recording_report:" { \"report\": true }\n",
  property:"P",grounding:[],work_limit:"1"} satisfies RecordingRequest;
const continuation = {...response,operation:"recording_continuation",trigger:0} satisfies RecordingRequest;
const identity = {source_sha256:"a".repeat(64),scenario:"A"};
const artifact = {...identity,property:"P",instance:{scope:{},bindings:[]},
  implementation_revision:"example",mapping_revision:"example",mapping_sha256:"a".repeat(64),
  recording_sha256:"a".repeat(64),completion:"complete" as const,work_limit:"1",work:"1"};
const observed = {ok:true,report:{...artifact,schema:"model-workbench/recording-check/v1",
  result:{status:"matched",steps:0,path:{initial:[],steps:[]}}}} satisfies Reply<"check_recording">;
const operated = {ok:true,report:{...artifact,schema:"model-workbench/operation-recording-check/v1",
  result:{status:"matched",command_ends:[],path:{initial:[],steps:[]}}}} satisfies Reply<"check_recording">;
const bound = {...identity,path_property:"Inv",recording_report_sha256:"a".repeat(64),
  property:"P",grounding:[],setup_work:"0"};
const finite = {ok:true,report:{...bound,kind:"recording_response",obligations:[],
  observed_states:1,cutoff:false,replay_work:"1",observation_work:"0"}} satisfies Reply<"recording_response">;
const future = {ok:true,report:{...bound,kind:"recording_continuation",trigger:0,
  outcome:{status:"cutoff"},continuation_work:"1"}} satisfies Reply<"recording_continuation">;
const digest = async (text: string) => createHash("sha256").update(text).digest("hex");

function engine(raw: string, receipt?: string): TestEngine {
  return {
    sent:null,
    execute(text: string) {this.sent = JSON.parse(text);return raw;},
    presentation_sha256() {return receipt;},
  };
}

test("recording checks select their mapping kind and bind the original bytes", async () => {
  const cases = [["observation",observed],["operation",operated]] satisfies [Request<"check_recording">["mapping_kind"], Reply<"check_recording">][];
  for (const [mapping_kind,reply] of cases) {
    const request = {...check,mapping_kind};
    const expectedRequest = structuredClone(request);
    const raw = JSON.stringify(reply,null,2) + "\n";
    const receipt = await digest(raw);
    const session = engine(raw,receipt);
    assert.deepEqual(await recordingReply(session,request,digest),{raw,reply,presentationSha256:receipt});
    assert.deepEqual(session.sent,expectedRequest);
    await assert.rejects(recordingReply(engine(raw,receipt),{...request,
      mapping_kind:mapping_kind === "operation" ? "observation" : "operation"},digest), /mapping kind/);
    await assert.rejects(recordingReply(engine(raw),request,digest), /changed in transit/);
    await assert.rejects(recordingReply(engine(raw,await digest(JSON.stringify(reply))),request,digest),
      /changed in transit/);
  }
});

test("recorded response and continuation evidence have separate shape checks and no raw receipt", async () => {
  const cases = [[response,finite,continuation],[continuation,future,response]] satisfies EvidenceCase[];
  for (const [input,reply,wrong] of cases) {
    const expectedRequest = structuredClone(input);
    const raw = JSON.stringify(reply);
    const session = engine(raw);
    session.presentation_sha256 = () => {throw Error("unexpected engine receipt");};
    const noDigest = () => {throw Error("unexpected receipt digest");};
    assert.deepEqual(await recordingReply(session,input,noDigest),{raw,reply,presentationSha256:undefined});
    assert.deepEqual(session.sent,expectedRequest);
    await assert.rejects(recordingReply(session,structuredClone(wrong),noDigest), /Invalid recording reply/);
  }
});

test("malformed nested grounding and contradictory check evidence fail before use", async () => {
  const diagnostic = {ok:false,error:{kind:"input",message:"unknown scenario",span:null}} satisfies Reply<"recording_response">;
  const session = engine(JSON.stringify(diagnostic));
  // @ts-expect-error Each grounding entry is a structured binding.
  const invalidGrounding: RecordingRequest = {...response,grounding:[1]};
  await assert.rejects(recordingReply(session,invalidGrounding,digest), /Invalid recording request/);
  assert.equal(session.sent,null);
  assert.deepEqual((await recordingReply(session,response,digest)).reply,diagnostic);
  const altered = {...observed,report:{...observed.report,result:{...observed.report.result,extra:true}}};
  const raw = JSON.stringify(altered);
  await assert.rejects(recordingReply(engine(raw,await digest(raw)),check,digest), /Invalid recording reply/);
});

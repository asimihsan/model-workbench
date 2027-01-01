import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {pathToFileURL} from "node:url";
import test from "node:test";

const path = process.env.WORKBENCH_RECORDING_WIRE;
assert.ok(path, "run contracts:stage-study-wire to stage recording transport");
const {recordingReply} = await import(pathToFileURL(path).href);
const check = {operation:"check_recording",source:"m",scenario:"A",mapping_kind:"observation",
  mapping:" { \"map\": true }\n",recording:" { \"events\": [] }\n",work_limit:"1"};
const response = {operation:"recording_response",source:"m",recording_report:" { \"report\": true }\n",
  property:"P",grounding:[],work_limit:"1"};
const continuation = {...response,operation:"recording_continuation",trigger:0};
const identity = {source_sha256:"a".repeat(64),scenario:"A"};
const artifact = {...identity,property:"P",instance:{scope:{},bindings:[]},
  implementation_revision:"example",mapping_revision:"example",mapping_sha256:"a".repeat(64),
  recording_sha256:"a".repeat(64),completion:"complete",work_limit:"1",work:"1"};
const observed = {ok:true,report:{...artifact,schema:"model-workbench/recording-check/v1",
  result:{status:"matched",steps:0,path:{initial:[],steps:[]}}}};
const operated = {ok:true,report:{...artifact,schema:"model-workbench/operation-recording-check/v1",
  result:{status:"matched",command_ends:[],path:{initial:[],steps:[]}}}};
const bound = {...identity,path_property:"Inv",recording_report_sha256:"a".repeat(64),
  property:"P",grounding:[],setup_work:"0"};
const finite = {ok:true,report:{...bound,kind:"recording_response",obligations:[],
  observed_states:1,cutoff:false,replay_work:"1",observation_work:"0"}};
const future = {ok:true,report:{...bound,kind:"recording_continuation",trigger:0,
  outcome:{status:"cutoff"},continuation_work:"1"}};
const digest = async text => createHash("sha256").update(text).digest("hex");

function engine(raw,receipt) {
  return {
    sent:null,
    execute(text) {this.sent = JSON.parse(text);return raw;},
    presentation_sha256() {return receipt;},
  };
}

test("recording checks select their mapping kind and bind the original bytes", async () => {
  for (const [mapping_kind,reply] of [["observation",observed],["operation",operated]]) {
    const request = {...check,mapping_kind};
    const raw = JSON.stringify(reply,null,2) + "\n";
    const receipt = await digest(raw);
    const session = engine(raw,receipt);
    assert.deepEqual(await recordingReply(session,request,digest),{raw,reply,presentationSha256:receipt});
    assert.deepEqual(session.sent,request);
    await assert.rejects(recordingReply(engine(raw,receipt),{...request,
      mapping_kind:mapping_kind === "operation" ? "observation" : "operation"},digest), /mapping kind/);
    await assert.rejects(recordingReply(engine(raw),request,digest), /changed in transit/);
    await assert.rejects(recordingReply(engine(raw,await digest(JSON.stringify(reply))),request,digest),
      /changed in transit/);
  }
});

test("recorded response and continuation evidence have separate shape checks and no raw receipt", async () => {
  for (const [input,reply,wrong] of [[response,finite,continuation],[continuation,future,response]]) {
    const raw = JSON.stringify(reply);
    const session = engine(raw);
    session.presentation_sha256 = () => {throw Error("unexpected engine receipt");};
    const noDigest = () => {throw Error("unexpected receipt digest");};
    assert.deepEqual(await recordingReply(session,input,noDigest),{raw,reply,presentationSha256:undefined});
    assert.deepEqual(session.sent,input);
    await assert.rejects(recordingReply(session,wrong,noDigest), /Invalid recording reply/);
  }
});

test("malformed nested grounding and contradictory check evidence fail before use", async () => {
  const diagnostic = {ok:false,error:{kind:"input",message:"unknown scenario",span:null}};
  const session = engine(JSON.stringify(diagnostic));
  await assert.rejects(recordingReply(session,{...response,grounding:[1]},digest), /Invalid recording request/);
  assert.equal(session.sent,null);
  assert.deepEqual((await recordingReply(session,response,digest)).reply,diagnostic);
  const altered = {...observed,report:{...observed.report,result:{...observed.report.result,extra:true}}};
  const raw = JSON.stringify(altered);
  await assert.rejects(recordingReply(engine(raw,await digest(raw)),check,digest), /Invalid recording reply/);
});

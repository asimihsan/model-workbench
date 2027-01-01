import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {pathToFileURL} from "node:url";
import {isDeepStrictEqual} from "node:util";
import test from "node:test";

const path = process.env.WORKBENCH_REDUCTION_WIRE;
assert.ok(path, "run contracts:stage-study-wire to stage reduction transport");
const {reductionReply,reductionReceipt} = await import(pathToFileURL(path).href);
const selection = {scenario:"A",property:"P",work_limit:"1",classes:[]};
const inspect = {operation:"inspect_reduction",source:"m",request:selection};
const check = {...inspect,operation:"check_reduced_safety"};
const identity = {source_sha256:"a".repeat(64),engine:{version:"0.1.0",revision:null}};
const planned = {ok:true,report:{schema:"model-workbench/reduction-plan/v1",...identity,
  request:selection,decision:{status:"cutoff",phase:"planning"},work:"1"}};
const checked = {ok:true,report:{kind:"reduced_safety_v1", trace:null,
  report:{schema:"model-workbench/reduced-safety-check/v1",...identity,
    request:{...selection,trace_requested:true}, trace:{status:"unavailable"},
    check:{status:"checked",result:{verdict:{kind:"cutoff",reason:"planning"},expectation:null,
      judgement:null,representatives:"0",generated_named_edges:"0",work:{used:"1",analysis:"0",replay:"0"}}}}}};
const digest = async text => createHash("sha256").update(text).digest("hex");

function engine(raw,receipt) {
  return {
    sent:null,
    execute(text) {this.sent = JSON.parse(text);return raw;},
    presentation_sha256() {return receipt;},
  };
}

test("reduction selects the correct reply family and binds original bytes", async () => {
  for (const [request,response,other] of [[inspect,planned,check],[check,checked,inspect]]) {
    const raw = JSON.stringify(response,null,2) + "\n";
    const receipt = await digest(raw);
    const session = engine(raw,receipt);
    assert.deepEqual(await reductionReply(session,request,digest),{raw,reply:response,presentationSha256:receipt});
    assert.deepEqual(session.sent,request);
    await assert.rejects(reductionReply(engine(raw,receipt),other,digest), /Invalid reduction reply/);
    await assert.rejects(reductionReply(engine(raw),request,digest), /changed in transit/);
    await assert.rejects(reductionReply(engine(raw,await digest(JSON.stringify(response))),request,digest),
      /changed in transit/);
  }
});

test("reduction rejects malformed arguments before dispatch and rejects altered reply shapes", async () => {
  const failure = {ok:false,error:{kind:"input",message:"unknown scenario",span:null}};
  const session = engine(JSON.stringify(failure));
  for (const patch of [{analysis_work_limit:null},{work_limit:0},{classes:[["S",["a","b"]]]}]) {
    await assert.rejects(reductionReply(session,{...inspect,request:{...selection,...patch}},digest),
      /Invalid reduction request/);
    assert.equal(session.sent,null);
  }
  assert.deepEqual((await reductionReply(session,check,digest)).reply,failure);
  for (const report of [{...planned.report,work:1},{...planned.report,request:{...selection,analysis_work_limit:null}},
    {...planned.report,engine:{...identity.engine,extra:true}}]) {
    const raw = JSON.stringify({ok:true,report});
    await assert.rejects(reductionReply(engine(raw,await digest(raw)),inspect,digest), /Invalid reduction reply/);
  }
  for (const mutate of [
    report=>report.report.trace.sha256 = "a".repeat(64),
    report=>report.report.trace = null,
    report=>report.report.source_sha256 = null,
    report=>report.report.binding_execution = null,
    report=>report.report.request.trace_requested = false,
    report=>report.report.request.empty_cache_limits = null,
  ]) {
    const altered = structuredClone(checked);
    mutate(altered.report);
    const raw = JSON.stringify(altered);
    await assert.rejects(reductionReply(engine(raw,await digest(raw)),check,digest), /Invalid reduction reply/);
  }
  const repeated = JSON.stringify(planned).replace('"ok":true','"ok":true,"ok":true');
  await assert.rejects(reductionReply(engine(repeated,await digest(repeated)),inspect,digest), /Duplicate key/);
});

test("the reduced-check receipt gives the Rust reader the original bytes after binding the request",async()=>{
  const report = structuredClone(checked.report);
  const source_sha256 = await digest(check.source);
  report.report.source_sha256 = source_sha256;
  const raw = JSON.stringify({ok:true,report},null,2)+"\n";
  const verified = [];
  const verify = async bytes => { verified.push(bytes); return bytes === raw; };
  const read = (text,request=check,verifier=verify) =>
    reductionReceipt(text,request,digest,isDeepStrictEqual,verifier);
  assert.deepEqual(await read(raw),{status:"cutoff",report,source_sha256});
  const altered = structuredClone(report);
  altered.report.check.result.work.foreign = "0";
  await assert.rejects(read(JSON.stringify({ok:true,report:altered})),/Invalid reduced check receipt/);
  await assert.rejects(read(raw,{...check,request:{...selection,work_limit:"2"}}),/changed in transit/);
  assert.deepEqual(verified,[raw]);
  await assert.rejects(read(raw,check,async()=>false),/changed in transit/);
});

import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {isDeepStrictEqual} from "node:util";
import test from "node:test";

import {reductionReply, reductionReceipt} from "./reduction-transport.mjs";
import type {ReductionRequest} from "./reduction-request.mjs";
import type {WireOperationMap} from "./wire-operation-map.mjs";

type Operation = ReductionRequest["operation"];
type Reply<Op extends Operation> = WireOperationMap[Op]["reply"];
type Case = {[Op in Operation]: [Extract<ReductionRequest, {operation: Op}>, Reply<Op>, ReductionRequest]}[Operation];
type TestEngine = Parameters<typeof reductionReply>[0] & {sent: unknown};

const selection: ReductionRequest["request"] = {scenario:"A",property:"P",work_limit:"1",classes:[]};
const inspect = {operation:"inspect_reduction",source:"m",request:selection} satisfies ReductionRequest;
const check = {...inspect,operation:"check_reduced_safety"} satisfies ReductionRequest;
const identity = {source_sha256:"a".repeat(64),engine:{version:"0.1.0",revision:null}};
const planned = {ok:true,report:{schema:"model-workbench/reduction-plan/v1",...identity,
  request:selection,decision:{status:"cutoff",phase:"planning"},work:"1"}} satisfies Reply<"inspect_reduction">;
const checked = {ok:true,report:{kind:"reduced_safety_v1", trace:null,
  report:{schema:"model-workbench/reduced-safety-check/v1",...identity,
    request:{...selection,trace_requested:true}, trace:{status:"unavailable"},
    check:{status:"checked",result:{verdict:{kind:"cutoff",reason:"planning"},expectation:null,
      judgement:null,representatives:"0",generated_named_edges:"0",work:{used:"1",analysis:"0",replay:"0"}}}}}} satisfies Reply<"check_reduced_safety">;
const digest = async (text: string) => createHash("sha256").update(text).digest("hex");

function engine(raw: string, receipt?: string): TestEngine {
  return {
    sent:null,
    execute(text: string) {this.sent = JSON.parse(text);return raw;},
    presentation_sha256() {return receipt;},
  };
}

test("reduction selects the correct reply family and binds original bytes", async () => {
  const cases = [[inspect,planned,check],[check,checked,inspect]] satisfies Case[];
  for (const [request,response,other] of cases) {
    const expectedRequest = structuredClone(request);
    const raw = JSON.stringify(response,null,2) + "\n";
    const receipt = await digest(raw);
    const session = engine(raw,receipt);
    assert.deepEqual(await reductionReply(session,request,digest),{raw,reply:response,presentationSha256:receipt});
    assert.deepEqual(session.sent,expectedRequest);
    await assert.rejects(reductionReply(engine(raw,receipt),structuredClone(other),digest), /Invalid reduction reply/);
    await assert.rejects(reductionReply(engine(raw),request,digest), /changed in transit/);
    await assert.rejects(reductionReply(engine(raw,await digest(JSON.stringify(response))),request,digest),
      /changed in transit/);
  }
});

test("reduction rejects malformed arguments before dispatch and rejects altered reply shapes", async () => {
  const failure = {ok:false,error:{kind:"input",message:"unknown scenario",span:null}} satisfies Reply<"check_reduced_safety">;
  const session = engine(JSON.stringify(failure));
  const malformedRequests: ReductionRequest[] = [
    // @ts-expect-error An analysis work limit cannot be null.
    {...inspect,request:{...selection,analysis_work_limit:null}},
    // @ts-expect-error A work limit must be a decimal string.
    {...inspect,request:{...selection,work_limit:0}},
    // @ts-expect-error A class is a named record, not a tuple.
    {...inspect,request:{...selection,classes:[["S",["a","b"]]]}},
  ];
  for (const request of malformedRequests) {
    await assert.rejects(reductionReply(session,request,digest), /Invalid reduction request/);
    assert.equal(session.sent,null);
  }
  assert.deepEqual((await reductionReply(session,check,digest)).reply,failure);
  for (const report of [{...planned.report,work:1},{...planned.report,request:{...selection,analysis_work_limit:null}},
    {...planned.report,engine:{...identity.engine,extra:true}}]) {
    const raw = JSON.stringify({ok:true,report});
    await assert.rejects(reductionReply(engine(raw,await digest(raw)),inspect,digest), /Invalid reduction reply/);
  }
  const report = checked.report.report;
  const malformedReports = [
    {...report, trace:{...report.trace,sha256:"a".repeat(64)}},
    {...report, trace:null},
    {...report, source_sha256:null},
    {...report, binding_execution:null},
    {...report, request:{...report.request,trace_requested:false}},
    {...report, request:{...report.request,empty_cache_limits:null}},
  ];
  for (const malformed of malformedReports) {
    const raw = JSON.stringify({...checked, report:{...checked.report, report:malformed}});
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
  const verified: string[] = [];
  const verify = async (bytes: string) => { verified.push(bytes); return bytes === raw; };
  const read = (text: string, request: ReductionRequest=check, verifier=verify) =>
    reductionReceipt(text,request,digest,isDeepStrictEqual,verifier);
  assert.deepEqual(await read(raw),{status:"cutoff",report,source_sha256});
  const result = report.report.check.result;
  const altered = {...report, report:{...report.report, check:{...report.report.check,
    result:{...result, work:{...result.work, foreign:"0"}},
  }}};
  await assert.rejects(read(JSON.stringify({ok:true,report:altered})),/Invalid reduced check receipt/);
  await assert.rejects(read(raw,{...check,request:{...selection,work_limit:"2"}}),/changed in transit/);
  assert.deepEqual(verified,[raw]);
  await assert.rejects(read(raw,check,async()=>false),/changed in transit/);
});

import assert from "node:assert/strict";
import test from "node:test";

import {continuationReply} from "./continuation-transport.mjs";
import type {ContinuationRequest} from "./continuation-request.mjs";
import type {ContinuationReply} from "./continuation-reply.mjs";

type Selection = Extract<ContinuationRequest["command"], {kind: "check"}>["selected"];
type TestEngine = Parameters<typeof continuationReply>[0] & {sent: unknown};

const selected: Selection = {action:"go",arguments:[],destination:[{name:"ready",value:{kind:"bool",value:true}}]};
const branch: Omit<ContinuationRequest, "command"> = {operation:"continuation",source:"m",scenario:"A",property:"P",
  trace:" { \"trace\": true }\n",instance:" { \"pin\": true }\n",through:0,work_limit:"4"};
const list = {...branch,command:{kind:"choices",limit:4}} satisfies ContinuationRequest;
const check = {...branch,command:{kind:"check",selected}} satisfies ContinuationRequest;
const common = {trace_sha256:"a".repeat(64),through:0,work:"1"};
const listed = {ok:true,report:{kind:"continuation_choices",...common,choices:[selected],completeness:"complete"}} satisfies ContinuationReply;
const checked = {ok:true,report:{kind:"continuation_check",...common,selected,
  outcome:"fair_failure",failure_trace:" { \"failure\": true }\n"}} satisfies ContinuationReply;

function engine(raw: string): TestEngine {
  return {
    sent:null,
    execute(text: string) {this.sent = JSON.parse(text); return raw;},
    presentation_sha256() {throw Error("Unexpected engine presentation call");},
  };
}

function digest(): never {
  throw Error("Unexpected transport digest call");
}

test("continuation transport binds choices and check replies to the command", async () => {
  const cases = [[list,listed],[check,checked]] satisfies [ContinuationRequest, ContinuationReply][];
  for (const [request,response] of cases) {
    const expectedRequest = structuredClone(request);
    const raw = JSON.stringify(response,null,2) + "\n";
    const session = engine(raw);
    assert.deepEqual(await continuationReply(session,request,digest),
      {raw,reply:response,presentationSha256:undefined});
    assert.deepEqual(session.sent,expectedRequest);
  }
  await assert.rejects(continuationReply(engine(JSON.stringify(listed)),check,digest), /does not match the command/);
  await assert.rejects(continuationReply(engine(JSON.stringify(checked)),list,digest), /does not match the command/);
});

test("continuation reply rejects contradictory failure traces, surplus fields and excess choices", async () => {
  const {failure_trace: _omitted, ...withoutTrace} = checked.report;
  const malformedReports = [
    {...checked.report, failure_trace: null},
    {...checked.report, outcome: "disabled"},
    withoutTrace,
    {...checked.report, selected: {...selected, extra: true}},
    {...checked.report, extra: true},
  ];
  for (const report of malformedReports) {
    const malformed = {...checked, report};
    await assert.rejects(continuationReply(engine(JSON.stringify(malformed)),check,digest), /Invalid continuation reply/);
  }
  const overflow = {...listed,report:{...listed.report,choices:Array.from({length: 65}, () => selected)}};
  await assert.rejects(continuationReply(engine(JSON.stringify(overflow)),list,digest), /Invalid continuation reply/);
  const repeated = JSON.stringify(listed).replace('"ok":true','"ok":true,"ok":true');
  await assert.rejects(continuationReply(engine(repeated),list,digest), /Duplicate key/);
});

test("invalid commands fail before execution and engine diagnostics remain available", async () => {
  const error = {ok:false,error:{kind:"input",message:"missing scenario",span:null}} satisfies ContinuationReply;
  const session = engine(JSON.stringify(error));
  const malformedRequests: ContinuationRequest[] = [
    {...list,command:{kind:"choices",limit:65}},
    // @ts-expect-error Work limits are decimal strings.
    {...list,work_limit:0},
    // @ts-expect-error The selected continuation is an object.
    {...check,command:{kind:"check",selected:[selected]}},
  ];
  for (const request of malformedRequests) {
    await assert.rejects(continuationReply(session,request,digest), /Invalid continuation request/);
    assert.equal(session.sent,null);
  }
  assert.deepEqual((await continuationReply(session,list,digest)).reply,error);
});

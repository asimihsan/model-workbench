import assert from "node:assert/strict";
import {pathToFileURL} from "node:url";
import test from "node:test";

const path = process.env.WORKBENCH_CONTINUATION_WIRE;
assert.ok(path, "run contracts:stage-study-wire to stage continuation transport");
const {continuationReply} = await import(pathToFileURL(path).href);
const selected = {action:"go",arguments:[],destination:[{name:"ready",value:{kind:"bool",value:true}}]};
const branch = {operation:"continuation",source:"m",scenario:"A",property:"P",
  trace:" { \"trace\": true }\n",instance:" { \"pin\": true }\n",through:0,work_limit:"4"};
const list = {...branch,command:{kind:"choices",limit:4}};
const check = {...branch,command:{kind:"check",selected}};
const common = {trace_sha256:"a".repeat(64),through:0,work:"1"};
const listed = {ok:true,report:{kind:"continuation_choices",...common,choices:[selected],completeness:"complete"}};
const checked = {ok:true,report:{kind:"continuation_check",...common,selected,
  outcome:"fair_failure",failure_trace:" { \"failure\": true }\n"}};

function engine(raw) {
  return {
    sent:null,
    execute(text) {this.sent = JSON.parse(text); return raw;},
    presentation_sha256() {throw Error("Unexpected engine presentation call");},
  };
}

function digest() {
  throw Error("Unexpected transport digest call");
}

test("continuation transport binds choices and check replies to the command", async () => {
  for (const [request,response] of [[list,listed],[check,checked]]) {
    const raw = JSON.stringify(response,null,2) + "\n";
    const session = engine(raw);
    assert.deepEqual(await continuationReply(session,request,digest),
      {raw,reply:response,presentationSha256:undefined});
    assert.deepEqual(session.sent,request);
  }
  await assert.rejects(continuationReply(engine(JSON.stringify(listed)),check,digest), /does not match the command/);
  await assert.rejects(continuationReply(engine(JSON.stringify(checked)),list,digest), /does not match the command/);
});

test("continuation reply rejects contradictory failure traces, surplus fields and excess choices", async () => {
  const edits = [
    report=>report.failure_trace = null,
    report=>report.outcome = "disabled",
    report=>delete report.failure_trace,
    report=>report.selected.extra = true,
    report=>report.extra = true,
  ];
  for (const edit of edits) {
    const malformed = structuredClone(checked);
    edit(malformed.report);
    await assert.rejects(continuationReply(engine(JSON.stringify(malformed)),check,digest), /Invalid continuation reply/);
  }
  const overflow = {...listed,report:{...listed.report,choices:Array(65).fill(selected)}};
  await assert.rejects(continuationReply(engine(JSON.stringify(overflow)),list,digest), /Invalid continuation reply/);
  const repeated = JSON.stringify(listed).replace('"ok":true','"ok":true,"ok":true');
  await assert.rejects(continuationReply(engine(repeated),list,digest), /Duplicate key/);
});

test("invalid commands fail before execution and engine diagnostics remain available", async () => {
  const error = {ok:false,error:{kind:"input",message:"missing scenario",span:null}};
  const session = engine(JSON.stringify(error));
  for (const request of [
    {...list,command:{kind:"choices",limit:65}},
    {...list,work_limit:0},
    {...check,command:{kind:"check",selected:[selected]}},
  ]) {
    await assert.rejects(continuationReply(session,request,digest), /Invalid continuation request/);
    assert.equal(session.sent,null);
  }
  assert.deepEqual((await continuationReply(session,list,digest)).reply,error);
});

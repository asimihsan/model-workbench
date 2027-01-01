import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import test from "node:test";

import {contrastReply} from "./contrast-transport.mjs";
import type {ContrastRequest} from "./contrast-request.mjs";
import type {ContrastReply} from "./contrast-reply.mjs";

type TestEngine = Parameters<typeof contrastReply>[0] & {sent: unknown};
type Success = Extract<ContrastReply, {ok: true}>;

const request: ContrastRequest = {operation:"contrast",mode:"behavior",source:"m",baseline:"A",alternative:"B",property:"P"};
const side: Success["report"]["baseline"] = {scenario:"A",origin:"search",search_status:"unstarted",result:null,
  diagnostic:null,assumptions:null,replay:null};
const response = {ok:true,report:{kind:"contrast",mode:"behavior",source_sha256:"a".repeat(64),
  property:"P",status:"cutoff",diagnostic:null,work:"0",work_limit:"0",work_is_lower_bound:false,
  instance:null,baseline:side,alternative:{...side,scenario:"B"},binding_changes:[],
  fairness_changes:null,assessment:{status:"unstarted",disposition:null},selected_state:null}} satisfies Success;
const digest = async (text: string) => createHash("sha256").update(text).digest("hex");

function engine(raw: string, receipt?: string): TestEngine {
  return {
    sent:null,
    execute(text: string) {this.sent = JSON.parse(text);return raw;},
    presentation_sha256() {return receipt;},
  };
}

test("contrast binds structured presentation to the original response and request", async () => {
  const raw = JSON.stringify(response,null,2) + "\n";
  const receipt = await digest(raw);
  const worker = engine(raw,receipt);
  const input = {...request,instance:null,work_limit:"0"};
  const expectedRequest = structuredClone(input);
  assert.deepEqual(await contrastReply(worker,input,digest), {raw,reply:response,presentationSha256:receipt});
  assert.deepEqual(worker.sent,expectedRequest);
  await assert.rejects(contrastReply(engine(raw,"stale"),request,digest), /changed in transit/);
  await assert.rejects(contrastReply(engine(raw,await digest(JSON.stringify(response))),request,digest),
    /changed in transit/);
  await assert.rejects(contrastReply(engine(raw),request,digest), /changed in transit/);
  const unused = engine(raw,receipt);
  // @ts-expect-error The work limit is a decimal string on the wire.
  const numericLimit: ContrastRequest = {...request, work_limit:0};
  await assert.rejects(contrastReply(unused,numericLimit,digest), /Invalid contrast request/);
  assert.equal(unused.sent,null);
});

test("contrast rejects wrong reply families and malformed nested evidence", async () => {
  const invalid = [
    {ok:true,report:{...response.report,kind:"replay"}},
    {ok:true,report:{...response.report,baseline:{...side,search_status:123}}},
    {ok:true,report:{...response.report,selected_state:{state:0}}},
    {ok:true,report:{...response.report,work:0}},
  ];
  for (const value of invalid) {
    const raw = JSON.stringify(value);
    await assert.rejects(contrastReply(engine(raw,await digest(raw)),request,digest), /Invalid contrast reply/);
  }
  const repeated = JSON.stringify(response).replace('"ok":true','"ok":true,"ok":true');
  await assert.rejects(contrastReply(engine(repeated,await digest(repeated)),request,digest), /Duplicate key/);
});

test("engine diagnostics remain distinguishable from incomplete checked contrasts", async () => {
  const failure = {ok:false,error:{kind:"input",message:"unknown scenario",span:null}} satisfies ContrastReply;
  const raw = JSON.stringify(failure);
  assert.deepEqual((await contrastReply(engine(raw),request,digest)).reply,failure);
});

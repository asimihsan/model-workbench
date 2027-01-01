import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import test from "node:test";

import {observationReply} from "./observation-transport.mjs";
import type {ObservationRequest} from "./observation-request.mjs";
import type {WireOperationMap} from "./wire-operation-map.mjs";

type Reply<Op extends ObservationRequest["operation"]> = WireOperationMap[Op]["reply"];
type LiveOperation = "invariant_coverage" | "pending_coverage";
type LiveCase = {[Op in LiveOperation]: [
  Extract<ObservationRequest, {operation: Op}>, Reply<Op>, ObservationRequest
]}[LiveOperation];
type TestEngine = Parameters<typeof observationReply>[0] & {sent: unknown};

const request = {source:"m",scenario:"A",property:"P",work_limit:"1"};
const invariant = {operation:"invariant_coverage",...request} satisfies ObservationRequest;
const pending = {operation:"pending_coverage",...request} satisfies ObservationRequest;
const property = {operation:"inspect_property",...request} satisfies ObservationRequest;
const identity = {source_sha256:"a".repeat(64),scenario:"A",property:"P"};
const bounds = {work_limit:"1",work:"0",states:"0",verdict:"cutoff"} as const;
const observed = {ok:true,report:{kind:"invariant_coverage_v1",...identity,...bounds,
  branches:{status:"observed",exhaustive:false,sites:[]},
  actions:{exhaustive:false,initialized_instances:"0",rows:[]}}} satisfies Reply<"invariant_coverage">;
const outstanding = {ok:true,report:{kind:"pending_coverage_v1",...identity,...bounds,
  exhaustive:false,rows:[{action:"go",named:"0",pending:"0",discharging:"0"}]}} satisfies Reply<"pending_coverage">;
const influence = {ok:true,report:{schema:"model-workbench/property-influence/v1",
  observations:{schema:"model-workbench/property-observations/v1",...identity,model:"M",query_kind:"invariant",
    types:{status:"unknown",reason:"cutoff"},sections:[],influence:"not_analyzed",
    expression_work:"0",expression_work_limit:"1"},
  influence:{status:"unknown",diagnostic:"cutoff",message:"work cutoff"},analysis_work:"0",analysis_work_limit:"1"}} satisfies Reply<"inspect_property">;
const digest = async (text: string) => createHash("sha256").update(text).digest("hex");

function engine(raw: string, receipt?: string): TestEngine {
  return {
    sent:null,
    execute(text: string) {this.sent = JSON.parse(text);return raw;},
    presentation_sha256() {return receipt;},
  };
}

test("live observations bind their own reply families and original bytes", async () => {
  const cases = [[invariant,observed,pending],[pending,outstanding,invariant]] satisfies LiveCase[];
  for (const [input,response,wrong] of cases) {
    const expectedRequest = structuredClone(input);
    const raw = JSON.stringify(response,null,2) + "\n";
    const receipt = await digest(raw);
    const session = engine(raw,receipt);
    assert.deepEqual(await observationReply(session,input,digest),{raw,reply:response,presentationSha256:receipt});
    assert.deepEqual(session.sent,expectedRequest);
    await assert.rejects(observationReply(engine(raw,receipt),structuredClone(wrong),digest), /Invalid observation reply/);
    await assert.rejects(observationReply(engine(raw,receipt),structuredClone(property),digest), /Invalid observation reply/);
    await assert.rejects(observationReply(engine(raw),input,digest), /changed in transit/);
    await assert.rejects(observationReply(engine(raw,await digest(JSON.stringify(response))),input,digest),
      /changed in transit/);
  }
});

test("property inspection validates structure without reading or computing a receipt", async () => {
  const raw = JSON.stringify(influence);
  const session = engine(raw);
  session.presentation_sha256 = () => {throw Error("Unexpected engine receipt");};
  const unexpectedDigest = () => {throw Error("Unexpected digest");};
  const reply = await observationReply(session,property,unexpectedDigest);
  assert.deepEqual(reply,{raw,reply:influence,presentationSha256:undefined});
  const malformed = {...influence,report:{...influence.report,analysis_work:0}};
  await assert.rejects(observationReply(engine(JSON.stringify(malformed)),property,unexpectedDigest), /Invalid observation reply/);
});

test("invalid requests fail before dispatch and bad nested live evidence cannot pass", async () => {
  const diagnostic = {ok:false,error:{kind:"input",message:"unknown scenario",span:null}} satisfies Reply<"invariant_coverage">;
  const session = engine(JSON.stringify(diagnostic));
  // @ts-expect-error Work limits are decimal strings.
  const numericLimit: ObservationRequest = {...invariant,work_limit:0};
  await assert.rejects(observationReply(session,numericLimit,digest), /Invalid observation request/);
  assert.equal(session.sent,null);
  assert.deepEqual((await observationReply(session,pending,digest)).reply,diagnostic);
  const invalid = {...outstanding,report:{...outstanding.report,rows:[{action:"go",named:"0",pending:0,discharging:"0"}]}};
  const raw = JSON.stringify(invalid);
  await assert.rejects(observationReply(engine(raw,await digest(raw)),pending,digest), /Invalid observation reply/);
});

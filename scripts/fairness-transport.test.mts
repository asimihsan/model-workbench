import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import test from "node:test";

import {fairnessReply} from "./fairness-transport.mjs";
import type {FairnessRequest} from "./fairness-request.mjs";
import type {WireOperationMap} from "./wire-operation-map.mjs";

type Operation = FairnessRequest["operation"];
type Request<Op extends Operation> = Extract<FairnessRequest, {operation: Op}>;
type Reply<Op extends Operation> = WireOperationMap[Op]["reply"];
type Case = {[Op in Operation]: [Request<Op>, Reply<Op>]}[Operation];
type TestEngine = Parameters<typeof fairnessReply>[0] & {sent: unknown};

const source_sha256 = "a".repeat(64);
const common = {source:"m",property:"P",work_limit:"1"};
const inspect: Request<"inspect_fairness"> = {operation:"inspect_fairness",scenario:"A",...common};
const relax: Request<"relax_fairness"> = {operation:"relax_fairness",scenario:"A",evidence_row:0,...common};
const compare: Request<"compare_fairness"> = {operation:"compare_fairness",scenarios:["B","A"],reuse_graph:false,...common};
const instance = {scope:{},bindings:[]};
const inspection = {ok:true,report:{kind:"fairness_assumptions_v1",source_sha256,
  pin_sha256:null,scenario:"A",property:"P",work_limit:"1",
  assumptions:{instance,work:"1",obligations:[],groups:[]}}} satisfies Reply<"inspect_fairness">;
const comparison = {ok:true,report:{kind:"fairness_comparison_v1",pin_sha256:null,
  comparison:{schema:"model-workbench/fairness/v1",engine:{version:"0.1.0",revision:null},
    source_sha256,diagnostic:null,request:{property:"P",mode:"scenarios",order:null,universe:null,
      scenarios:[{ordinal:0,scenario:"B"},{ordinal:1,scenario:"A"}],
      instance_requested:false,instance:null,trace_requested:false,reuse_graph:false,work_limit:"1"},
    rows:[],summary:null}}} satisfies Reply<"compare_fairness">;
const relaxation = {ok:true,report:{kind:"fairness_relaxation_v1",
  selected_evidence:{ordinal:0,artifact:{status:"missing_row"}},
  relaxation:{schema:"model-workbench/fairness-relaxation/v1",source_sha256,pin_sha256:null,
    scenario:"A",property:"P",instance,inspection_work:"1",inspection_limit:"1",
    rules:[],unlabeled_untested:0,combinations_tested:false,rows:[],comparison:"partial",
    evidence:"partial",work_limit:"1",check_work:"0",verified_replay_work:"0",remaining:"1"}}} satisfies Reply<"relax_fairness">;
const digest = async (text: string) => createHash("sha256").update(text).digest("hex");

function engine(raw: string, receipt?: string): TestEngine {
  return {
    sent:null,
    execute(text: string) {this.sent = JSON.parse(text);return raw;},
    presentation_sha256() {return receipt;},
  };
}

test("each fairness operation binds the generated family and original reply bytes", async () => {
  const cases = [[inspect,inspection],[compare,comparison],[relax,relaxation]] satisfies Case[];
  for (const [request,response] of cases) {
    const raw = JSON.stringify(response,null,2) + "\n";
    const receipt = await digest(raw);
    const session = engine(raw,receipt);
    const expectedRequest = structuredClone(request);
    assert.deepEqual(await fairnessReply(session,request,digest), {raw,reply:response,presentationSha256:receipt});
    assert.deepEqual(session.sent,expectedRequest);
    await assert.rejects(fairnessReply(engine(raw),request,digest), /changed in transit/);
    await assert.rejects(fairnessReply(engine(raw,await digest(JSON.stringify(response))),request,digest),
      /changed in transit/);
    for (const [wrongRequest] of cases.filter(([candidate]) => candidate !== request)) {
      await assert.rejects(fairnessReply(engine(raw,receipt),structuredClone(wrongRequest),digest), /Invalid fairness reply/);
    }
  }
});

test("fairness rejects malformed operands before execution and cannot bless malformed evidence", async () => {
  const raw = JSON.stringify(inspection);
  const receipt = await digest(raw);
  const session = engine(raw,receipt);
  const invalidRequests: FairnessRequest[] = [
    // @ts-expect-error An instance can be omitted, but cannot be null.
    {...inspect,instance:null},
    {...compare,coordinates:[[256]]},
    {...relax,evidence_row:64},
  ];
  for (const request of invalidRequests) {
    await assert.rejects(fairnessReply(session,request,digest), /Invalid fairness request/);
    assert.equal(session.sent,null);
  }
  const altered = {...inspection,report:{...inspection.report,
    assumptions:{...inspection.report.assumptions,work:1}}};
  const invalid = JSON.stringify(altered);
  await assert.rejects(fairnessReply(engine(invalid,await digest(invalid)),inspect,digest), /Invalid fairness reply/);
  const comparisonRequest = comparison.report.comparison.request;
  const badScenarios = comparisonRequest.scenarios.map((scenario, index) =>
    index === 0 ? {...scenario, coordinates:null} : scenario);
  const badReplies: [FairnessRequest, unknown][] = [
    [inspect, {...inspection,report:{...inspection.report,
      assumptions:{...inspection.report.assumptions,extra:true}}}],
    [compare, {...comparison,report:{...comparison.report,comparison:{...comparison.report.comparison,
      request:{...comparisonRequest,scenarios:badScenarios}}}}],
    [relax, {...relaxation,report:{...relaxation.report,selected_evidence:null}}],
  ];
  for (const [request,changed] of badReplies) {
    const text = JSON.stringify(changed);
    await assert.rejects(fairnessReply(engine(text,await digest(text)),request,digest), /Invalid fairness reply/);
  }
  const repeated = raw.replace('"pin_sha256":null','"pin_sha256":null,"pin_sha256":null');
  await assert.rejects(fairnessReply(engine(repeated,await digest(repeated)),inspect,digest), /Duplicate key/);
  const error = {ok:false,error:{kind:"input",message:"unknown scenario",span:null}} satisfies Reply<"inspect_fairness">;
  assert.deepEqual((await fairnessReply(engine(JSON.stringify(error)),inspect,digest)).reply,error);
});

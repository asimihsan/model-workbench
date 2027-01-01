import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import test from "node:test";

import {checkReply, ordinaryAttachmentReceipt} from "./check-transport.mjs";
import type {CheckRequest} from "./check-request.mjs";
import type {OrdinaryCheckReply} from "./ordinary-check-reply.mjs";
import type {VerifiedCheckReply} from "./verified-check-reply.mjs";

type OrdinaryRequest = Extract<CheckRequest, {operation: "check"}>;
type OrdinaryReport = Extract<OrdinaryCheckReply, {ok: true}>["report"];
type VerifiedReport = Extract<VerifiedCheckReply, {ok: true}>["report"];
type AttachmentFlags = Pick<OrdinaryRequest, "include_instance" | "include_trace">;
type OrdinaryCase = [AttachmentFlags, OrdinaryReport];

const digest = async (raw: string) => createHash("sha256").update(raw).digest("hex");

const selection = {model: "M", scenario: "S", property: "P", scope: {}, bindings: []};
const stats = {work: "0", structural_work: "0", transition_work: "0", candidates_started: "0",
  admissible_instances: "0", states: "0", named_edges: "0"};
const execution = {mode: "auto", direct_initialization: false, direct_actions: 0} as const;
const ordinary = {selection, outcome: "cutoff", expectation: null, engine: "generic",
  coverage: "labeled", execution, stats} as const;
const attachment = {source_sha256: await digest("model M {}"), generation: "auto", work_limit: "0"} as const;
const instance = {instance_artifact: null, instance_sha256: null};
const trace = {trace: null, trace_sha256: null};
const request: OrdinaryRequest = {operation: "check", source: "model M {}", scenario: "S", property: "P"};
const receiptRequest: OrdinaryRequest = {...request, options:{work_limit:"0",generation:"auto",execution:"auto"}};
const evidence: Parameters<typeof ordinaryAttachmentReceipt>[3] = {
  summarize: report => ({status:report.outcome}),
  traceMatches: async report => report.trace === null,
  instanceMatches: async report => report.instance_artifact === null,
};

function engine(raw: string, receipt?: string) {
  return {execute: () => raw, presentation_sha256: () => receipt};
}
const rawReply = (report: unknown) => JSON.stringify({ok: true, report});

test("ordinary phases distinguish full reports and each requested attachment pair", async () => {
  const shapes: [OrdinaryCase, OrdinaryCase, OrdinaryCase, OrdinaryCase] = [
    [{}, {kind: "check", ...ordinary, instance: null, witness: null, lasso: null, trace: null,
      instance_artifact: null}],
    [{include_trace: true}, {kind: "check_trace_v1", ...ordinary, ...attachment, ...trace}],
    [{include_instance: true}, {kind: "check_artifacts_v1", ...ordinary, ...attachment, ...instance}],
    [{include_instance: true, include_trace: true},
      {kind: "check_artifacts_v1", ...ordinary, ...attachment, ...instance, ...trace}],
  ];
  for (const [flags, report] of shapes) {
    const raw = rawReply(report);
    const receipt = Object.keys(flags).length ? await digest(raw) : undefined;
    const {reply} = await checkReply(engine(raw, receipt), {...request, ...flags}, digest);
    assert.ok(reply.ok);
    assert.deepEqual(reply.report, report);
    if (Object.keys(flags).length) {
      assert.deepEqual(await ordinaryAttachmentReceipt(raw,{...receiptRequest,...flags},digest,evidence), {
        status:"cutoff", source_sha256:attachment.source_sha256,
        ...(flags.include_trace ? {trace:null} : {}), ...(flags.include_instance ? {instance_artifact:null} : {}),
      });
    } else {
      await assert.rejects(ordinaryAttachmentReceipt(raw,receiptRequest,digest,evidence), /Invalid ordinary attachment request/);
    }
  }
  const [, [traceFlags, traceReport], [instanceFlags, instanceReport], [bothFlags, bothReport]] = shapes;
  for (const [flags, report] of [
    [traceFlags, {...traceReport, instance_artifact: null}],
    [instanceFlags, {...instanceReport, trace: null}],
    [bothFlags, {...bothReport, trace_sha256: undefined}],
    [traceFlags, {...traceReport, trace: undefined}],
    [instanceFlags, {...instanceReport, instance_sha256: undefined}],
  ] satisfies [AttachmentFlags, unknown][]) {
    const raw = rawReply(report);
    await assert.rejects(checkReply(engine(raw, await digest(raw)), {...request, ...flags}, digest),
      /Invalid ordinary check reply/);
    await assert.rejects(ordinaryAttachmentReceipt(raw,{...receiptRequest,...flags},digest,evidence),
      /Invalid ordinary attachment receipt/);
  }
});

test("ordinary receipts ignore inherited fields for unrequested attachments", async () => {
  const cases = [
    {
      flags:{include_trace:true}, report:{kind:"check_trace_v1",...ordinary,...attachment,...trace},
      inherited:instance, expected:{trace:null},
    },
    {
      flags:{include_instance:true}, report:{kind:"check_artifacts_v1",...ordinary,...attachment,...instance},
      inherited:trace, expected:{instance_artifact:null},
    },
  ] as const;
  for (const {flags,report,inherited,expected} of cases) {
    const raw = rawReply(report);
    const saved = Object.keys(inherited).map(key => [key,Object.getOwnPropertyDescriptor(Object.prototype,key)] as const);
    try {
      for (const key of Object.keys(inherited)) {
        Object.defineProperty(Object.prototype,key,{configurable:true,writable:true,value:null});
      }
      assert.deepEqual(await ordinaryAttachmentReceipt(raw,{...receiptRequest,...flags},digest,evidence),
        {status:"cutoff",source_sha256:attachment.source_sha256,...expected});
    } finally {
      for (const [key,descriptor] of saved) {
        if (descriptor) Object.defineProperty(Object.prototype,key,descriptor);
        else assert.equal(Reflect.deleteProperty(Object.prototype,key),true);
      }
    }
  }
});

test("checks bind a successful receipt to the original serialized bytes", async () => {
  const verifiedRequest: CheckRequest = {...request, operation: "check_verified", solver: "exhaustive"};
  const result: VerifiedReport["result"] = {source_sha256: "digest", selection,
    solver: {requested: "exhaustive", selected: "exhaustive", reason: "explicit"},
    verdict: "cutoff", expectation: null, judgement: null, instance: null, work_limit: "0",
    evidence: {kind: "exhaustive", generation: "generic", coverage: "labeled", execution, stats,
      witness: null, lasso: null}};
  const report: VerifiedReport = {kind: "verified_check", result, instance_artifact: null, trace: null};
  const raw = rawReply(report);
  await assert.rejects(checkReply(engine(raw), verifiedRequest, digest), /changed in transit/);
  await assert.rejects(checkReply(engine(raw + " ", await digest(raw)), verifiedRequest, digest), /changed in transit/);
  const {reply} = await checkReply(engine(raw, await digest(raw)), verifiedRequest, digest);
  assert.ok(reply.ok);
  assert.deepEqual(reply.report, report);
  let lastReceipt = await digest(raw);
  const reading = checkReply({
    execute: () => raw,
    presentation_sha256: () => lastReceipt,
  }, verifiedRequest, digest);
  lastReceipt = "a later receipt";
  assert.equal((await reading).presentationSha256, await digest(raw));

  const wrong = rawReply({...report, pin_sha256: null});
  await assert.rejects(checkReply(engine(wrong, await digest(wrong)), verifiedRequest, digest),
    /Invalid verified check reply/);
  const error = JSON.stringify({ok: false, error: {kind: "input", message: "bad model", span: null}});
  assert.equal((await checkReply(engine(error), verifiedRequest, digest)).reply.ok, false);
});

test("positional, overflow and duplicate forms do not reach the ordinary consumer", async () => {
  const invalidOptions: CheckRequest[] = [
    // @ts-expect-error Positional options are rejected at compile time and runtime.
    {...request, options: [null, "auto", "auto", null]},
    {...request, options: {work_limit: "18446744073709551616"}},
    // @ts-expect-error Legacy variant records are not valid execution options.
    {...request, options: {execution: {auto: null}}},
  ];
  const unexpectedCall = () => assert.fail("engine must not be called");
  for (const bad of invalidOptions) {
    await assert.rejects(checkReply({execute: unexpectedCall, presentation_sha256: unexpectedCall}, bad, digest),
      /Invalid check request/);
  }
  await assert.rejects(checkReply(engine('{"ok":false,"\\u006fk":true,"report":{}}'), request, digest),
    /Duplicate key/);
});

test("large escaped artifact strings remain valid in full and trace replies", async () => {
  const large = '\"escaped\":{}\n'.repeat(600000);
  const full = rawReply({
    kind: "check",
    ...ordinary,
    instance: null,
    instance_artifact: null,
    witness: null,
    lasso: null,
    trace: large,
  } satisfies OrdinaryReport);
  const compact = rawReply({kind: "check_trace_v1", ...ordinary, ...attachment,
    trace: large, trace_sha256: await digest(large)} satisfies OrdinaryReport);
  const fullReply = (await checkReply(engine(full), request, digest)).reply;
  assert.ok(fullReply.ok && fullReply.report.kind === "check");
  assert.equal(fullReply.report.trace, large);

  const compactReply = (await checkReply(engine(compact, await digest(compact)),
    {...request, include_trace: true}, digest)).reply;
  assert.ok(compactReply.ok && compactReply.report.kind === "check_trace_v1");
  assert.equal(compactReply.report.trace, large);
});

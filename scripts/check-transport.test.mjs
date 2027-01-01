import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {pathToFileURL} from "node:url";
import test from "node:test";

const path = process.env.WORKBENCH_CHECK_WIRE;
assert.ok(path, "run contracts:stage-study-wire to stage the check adapter");
const {checkReply,readOrdinaryAttachment} = await import(pathToFileURL(path).href);
const digest = async raw => createHash("sha256").update(raw).digest("hex");

const selection = {model: "M", scenario: "S", property: "P", scope: {}, bindings: []};
const stats = {work: "0", structural_work: "0", transition_work: "0", candidates_started: "0",
  admissible_instances: "0", states: "0", named_edges: "0"};
const execution = {mode: "auto", direct_initialization: false, direct_actions: 0};
const ordinary = {selection, outcome: "cutoff", expectation: null, engine: "generic",
  coverage: "labeled", execution, stats};
const attachment = {source_sha256: "digest", generation: "auto", work_limit: "0"};
const instance = {instance_artifact: null, instance_sha256: null};
const trace = {trace: null, trace_sha256: null};
const request = {operation: "check", source: "model M {}", scenario: "S", property: "P"};

function engine(raw, receipt) {
  return {execute: () => raw, presentation_sha256: () => receipt};
}
const rawReply = report => JSON.stringify({ok: true, report});

test("ordinary phases distinguish full reports and each requested attachment pair", async () => {
  const shapes = [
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
    assert.deepEqual((await checkReply(engine(raw, receipt), {...request, ...flags}, digest)).reply.report, report);
    if (Object.keys(flags).length) {
      assert.deepEqual(await readOrdinaryAttachment(raw,{...request,...flags}),report);
    } else {
      await assert.rejects(readOrdinaryAttachment(raw,request), /Invalid ordinary attachment request/);
    }
  }
  const [, [traceFlags, traceReport], [instanceFlags, instanceReport], [bothFlags, bothReport]] = shapes;
  for (const [flags, report] of [
    [traceFlags, {...traceReport, instance_artifact: null}],
    [instanceFlags, {...instanceReport, trace: null}],
    [bothFlags, {...bothReport, trace_sha256: undefined}],
    [traceFlags, {...traceReport, trace: undefined}],
    [instanceFlags, {...instanceReport, instance_sha256: undefined}],
  ]) {
    const raw = rawReply(report);
    await assert.rejects(checkReply(engine(raw, await digest(raw)), {...request, ...flags}, digest),
      /Invalid ordinary check reply/);
  }
});

test("checks bind a successful receipt to the original serialized bytes", async () => {
  const verifiedRequest = {...request, operation: "check_verified", solver: "exhaustive"};
  const result = {source_sha256: "digest", selection,
    solver: {requested: "exhaustive", selected: "exhaustive", reason: "explicit"},
    verdict: "cutoff", expectation: null, judgement: null, instance: null, work_limit: "0",
    evidence: {kind: "exhaustive", generation: "generic", coverage: "labeled", execution, stats,
      witness: null, lasso: null}};
  const report = {kind: "verified_check", result, instance_artifact: null, trace: null};
  const raw = rawReply(report);
  await assert.rejects(checkReply(engine(raw), verifiedRequest, digest), /changed in transit/);
  await assert.rejects(checkReply(engine(raw + " ", await digest(raw)), verifiedRequest, digest), /changed in transit/);
  assert.deepEqual((await checkReply(engine(raw, await digest(raw)), verifiedRequest, digest)).reply.report, report);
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
  for (const bad of [
    {...request, options: [null, "auto", "auto", null]},
    {...request, options: {work_limit: "18446744073709551616"}},
    {...request, options: {execution: {auto: null}}},
  ]) {
    await assert.rejects(checkReply({execute() { assert.fail("engine must not be called"); }}, bad, digest),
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
  });
  const compact = rawReply({kind: "check_trace_v1", ...ordinary, ...attachment,
    trace: large, trace_sha256: await digest(large)});
  assert.equal((await checkReply(engine(full), request, digest)).reply.report.trace, large);
  assert.equal((await checkReply(engine(compact, await digest(compact)),
    {...request, include_trace: true}, digest)).reply.report.trace, large);
});

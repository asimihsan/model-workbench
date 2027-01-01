import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import test from "node:test";

import {isOutputLimit, studyReply} from "./study-transport.mjs";
import type {StudyBatchReport} from "./study-batch-report.mjs";
import type {StudyBatchRequest} from "./study-batch-request.mjs";

const request: StudyBatchRequest = {operation: "study_safety_batch", source: "model M {}", share_safety: true,
  filters: {scenarios: ["S"], properties: ["P"]}};
const expectedRequest = structuredClone(request);
const digest = async (raw: string) => createHash("sha256").update(raw).digest("hex");
const doesNotApply = () => assert.fail("Unexpected call");
const unexpectedValidation = (_value: unknown): _value is StudyBatchReport => doesNotApply();

async function engineReturning(raw: string, receipt = raw) {
  const checksum = await digest(receipt);
  return {
    execute(text: string) {
      assert.deepEqual(JSON.parse(text), expectedRequest, "schema defaults must not mutate the request");
      return raw;
    },
    presentation_sha256: () => checksum,
  };
}

test("successful study results require original bytes, then validate the report once", async () => {
  const report: StudyBatchReport = {
    kind: "study_safety_batch_v1",
    source_sha256: await digest(request.source),
    work_limit_per_query: "0",
    share_safety_requested: true,
    shared_groups: "0",
    rows: [{
      query: {scenario: "S", property: "P", kind: "invariant"},
      check: {status: "error", diagnostic: {kind: "input", message: "example diagnostic", span: null}},
      trace: null,
    }],
  };
  const raw = JSON.stringify({ok: true, report}) + "\n";
  const engine = await engineReturning(raw);
  let checked = 0;
  const validated = await studyReply(engine, request, (value): value is StudyBatchReport => {
    checked++;
    assert.deepEqual(value, report);
    return true;
  }, digest);
  assert.deepEqual(validated, {ok: true, report});
  assert.equal(checked, 1);
  const changed = await engineReturning(raw, raw.trimEnd());
  await assert.rejects(studyReply(changed, request, unexpectedValidation, digest), /changed in transit/);
  await assert.rejects(studyReply(engine, request, (_value): _value is StudyBatchReport => false, digest), /Invalid shared safety report/);
});

test("only the explicit output-byte cutoff maps to the tool limit", async () => {
  for (const limit of [undefined, "output_bytes"]) {
    const raw = JSON.stringify({ok: false, error: {kind: "cutoff", message: "limit", span: null, limit}});
    const result = await studyReply(await engineReturning(raw), request, unexpectedValidation, doesNotApply);
    assert.ok(!result.ok);
    assert.equal(isOutputLimit(result), limit === "output_bytes");
  }
  for (const value of [
    {ok: true, error: {kind: "input", message: "bad", span: null}},
    {ok: false, error: {kind: "input", limit: "output_bytes", message: "bad", span: null}},
    {ok: false, error: ["cutoff", "output_bytes", "bad", null]},
  ]) {
    const engine = await engineReturning(JSON.stringify(value));
    await assert.rejects(studyReply(engine, request, unexpectedValidation, doesNotApply), /Invalid shared safety reply/);
  }
});

test("invalid study requests stop before an engine call", async () => {
  const engine = {execute: doesNotApply, presentation_sha256: doesNotApply};
  const malformedRequests: StudyBatchRequest[] = [
    // @ts-expect-error Positional filters are rejected at compile time and runtime.
    {...request, filters: [[], []]},
    // @ts-expect-error Legacy variant records are not valid solver options.
    {...request, solver: {auto: null}},
  ];
  for (const malformed of malformedRequests) {
    await assert.rejects(studyReply(engine, malformed, unexpectedValidation, doesNotApply), /Invalid shared safety request/);
  }
});


test("duplicate status or escaped diagnostic keys cannot become tool outcomes", async () => {
  for (const raw of [
    '{"ok":false,"ok":true,"report":{}}',
    String.raw`{"ok":false,"error":{"kind":"input","\u006bind":"cutoff","message":"bad","span":null,"limit":"output_bytes"}}`,
    '{"ok":false,"error":{"kind":"cutoff","message":"bad","span":null,"limit":"other","limit":"output_bytes"}}',
  ]) {
    const engine = await engineReturning(raw);
    await assert.rejects(studyReply(engine, request, unexpectedValidation, doesNotApply), /Duplicate key/);
  }
  const prose = 'Keys such as "kind": "input" are ordinary message text.';
  const raw = JSON.stringify({ok: false, error: {kind: "input", message: prose, span: null}});
  const reply = await studyReply(await engineReturning(raw), request, unexpectedValidation, doesNotApply);
  assert.ok(!reply.ok);
  assert.equal(reply.error.message, prose);
});

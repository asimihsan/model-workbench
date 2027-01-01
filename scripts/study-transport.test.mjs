import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {pathToFileURL} from "node:url";
import test from "node:test";

const built = process.env.WORKBENCH_STUDY_WIRE;
assert.ok(built, "Run the contracts:stage-study-wire task to generate the adapter");
const {studyReply, isOutputLimit} = await import(pathToFileURL(built));
const request = {operation: "study_safety_batch", source: "model M {}", share_safety: true,
  filters: {scenarios: ["S"], properties: ["P"]}};
const digest = async raw => createHash("sha256").update(raw).digest("hex");
const doesNotApply = () => { throw new Error("Unexpected call"); };

async function engineReturning(raw, receipt = raw) {
  const checksum = await digest(receipt);
  return {
    execute(text) {
      assert.deepEqual(JSON.parse(text), request, "schema defaults must not mutate the request");
      return raw;
    },
    presentation_sha256: () => checksum,
  };
}

test("successful study results require original bytes, then validate the report once", async () => {
  const report = {kind: "study_safety_batch_v1", rows: []};
  const raw = JSON.stringify({ok: true, report}) + "\n";
  const engine = await engineReturning(raw);
  let checked = 0;
  const validated = await studyReply(engine, request, value => {
    checked++;
    assert.deepEqual(value, report);
    return true;
  }, digest);
  assert.deepEqual(validated, {ok: true, report});
  assert.equal(checked, 1);
  const changed = await engineReturning(raw, raw.trimEnd());
  await assert.rejects(studyReply(changed, request, doesNotApply, digest), /changed in transit/);
  await assert.rejects(studyReply(engine, request, () => false, digest), /Invalid shared safety report/);
});

test("only the explicit output-byte cutoff maps to the tool limit", async () => {
  for (const limit of [undefined, "output_bytes"]) {
    const raw = JSON.stringify({ok: false, error: {kind: "cutoff", message: "limit", span: null, limit}});
    const result = await studyReply(await engineReturning(raw), request, doesNotApply, doesNotApply);
    assert.equal(result.ok, false);
    assert.equal(isOutputLimit(result), limit === "output_bytes");
  }
  for (const value of [
    {ok: true, error: {kind: "input", message: "bad", span: null}},
    {ok: false, error: {kind: "input", limit: "output_bytes", message: "bad", span: null}},
    {ok: false, error: ["cutoff", "output_bytes", "bad", null]},
  ]) {
    const engine = await engineReturning(JSON.stringify(value));
    await assert.rejects(studyReply(engine, request, doesNotApply, doesNotApply), /Invalid shared safety reply/);
  }
});

test("invalid study requests stop before an engine call", async () => {
  const engine = {execute: doesNotApply, presentation_sha256: doesNotApply};
  for (const malformed of [{...request, filters: [[], []]}, {...request, solver: {auto: null}}]) {
    await assert.rejects(studyReply(engine, malformed, doesNotApply, doesNotApply), /Invalid shared safety request/);
  }
});


test("duplicate status or escaped diagnostic keys cannot become tool outcomes", async () => {
  for (const raw of [
    '{"ok":false,"ok":true,"report":{}}',
    String.raw`{"ok":false,"error":{"kind":"input","\u006bind":"cutoff","message":"bad","span":null,"limit":"output_bytes"}}`,
    '{"ok":false,"error":{"kind":"cutoff","message":"bad","span":null,"limit":"other","limit":"output_bytes"}}',
  ]) {
    const engine = await engineReturning(raw);
    await assert.rejects(studyReply(engine, request, doesNotApply, doesNotApply), /Duplicate key/);
  }
  const prose = 'Keys such as "kind": "input" are ordinary message text.';
  const raw = JSON.stringify({ok: false, error: {kind: "input", message: prose, span: null}});
  assert.equal((await studyReply(await engineReturning(raw), request, doesNotApply, doesNotApply)).error.message, prose);
});

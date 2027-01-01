import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {pathToFileURL} from "node:url";
import test from "node:test";

const path = process.env.WORKBENCH_DESCRIBE_WIRE;
assert.ok(path, "run contracts:stage-study-wire to stage the Describe adapter");
const {describe, describeReply} = await import(pathToFileURL(path).href);
const digest = async raw => createHash("sha256").update(raw).digest("hex");
const request = {
  operation: "describe",
  source: "model M {}",
  include_variables: true,
  filters: {scenarios: ["S"], properties: []},
};
const query = {scenario: "S", property: "P", kind: "temporal", expectation: "holds"};
const report = {
  kind: "description",
  description: {model: "M", queries: [query]},
  variables: ["position"],
  selection: {indices: [0], missing_combinations: "0", missing_examples: []},
};
const rawReply = value => JSON.stringify({ok: true, report: value});
function engine(raw, receipt) {
  return {
    execute: () => raw,
    presentation_sha256: () => receipt,
    matches_action_locations: () => false,
  };
}

test("a declaration is bound to ordered selection and filters", async () => {
  assert.deepEqual(await describe(engine(rawReply(report)), request, "unused", digest), {
    status: "declared",
    model: "M",
    queries: [query],
    variables: ["position"],
    selection: {scenarios: ["S"], properties: [], indices: [0], missing_combinations: "0"},
  });
  const altered = {...report, selection: {...report.selection, indices: [1]}};
  await assert.rejects(describe(engine(rawReply(altered)), request, "unused", digest), /selection/);
  await assert.rejects(describe(engine(rawReply(report)), {...request, filters: [[], []]}, "unused", digest),
    /Invalid describe request/);
});

test("empty filters and omitted filters project the same declaration", async () => {
  const {selection, ...unfiltered} = report;
  const {filters, ...omitted} = request;
  const empty = {...omitted, filters: {scenarios: [], properties: []}};
  const raw = rawReply(unfiltered);
  assert.deepEqual(await describe(engine(raw), empty, "unused", digest),
    await describe(engine(raw), omitted, "unused", digest));
  await assert.rejects(describe(engine(rawReply(report)), empty, "unused", digest), /Unexpected declaration selection/);
});

test("only requested advisory data requires the raw digest", async () => {
  const guarded = {...request, include_fairness_groups: true};
  const raw = rawReply({...report, fairness_groups: [0]});
  await assert.rejects(describe(engine(raw), guarded, "unused", digest), /changed in transit/);
  await assert.rejects(describe(engine(raw + " ", await digest(raw)), guarded, "unused", digest), /changed in transit/);
  assert.deepEqual((await describe(engine(raw, await digest(raw)), guarded, "unused", digest)).fairness_groups, [0]);
  const failure = JSON.stringify({ok: false, error: {kind: "input", message: "invalid model", span: null}});
  assert.equal((await describe(engine(failure), guarded, "unused", digest)).status, "diagnostic");
});

test("positional records and duplicate keys fail before projection", async () => {
  for (const raw of [
    rawReply({...report, description: ["M", [query]]}),
    rawReply({...report, kind: {description: null}}),
    rawReply({...report, variables: null}),
    rawReply(report).replace('"ok":true', '"ok":false,"\\u006fk":true'),
  ]) {
    await assert.rejects(describe(engine(raw), request, "unused", digest),
      /Invalid|Duplicate key/);
  }
});

test("source-only consumers require a genuine declaration reply", async () => {
  const sourceOnly = {operation: "describe", source: request.source};
  const minimal = {kind: "description", description: {model: "M", queries: []}};
  const valid = await describeReply(engine(rawReply(minimal)), sourceOnly, digest);
  assert.equal(valid.report.description.model, "M");
  const corrupt = JSON.stringify({ok: false, report: minimal});
  await assert.rejects(describeReply(engine(corrupt), sourceOnly, digest), /Invalid describe reply/);
  const duplicate = rawReply(minimal).replace('"model":"M"', '"model":"forged","model":"M"');
  await assert.rejects(describeReply(engine(duplicate), sourceOnly, digest), /Duplicate key/);
});

import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import test from "node:test";

// The staging task type-checks against the source and executes the emitted adapter.
import {describe, describeReply} from "./describe-transport.mjs";
import type {DescribeRequest} from "./describe-request.mjs";
import type {DescribeReply} from "./describe-reply.mjs";

type Report = Extract<DescribeReply, {ok: true}>["report"];
type Query = Report["description"]["queries"][number];

const digest = async (raw: string) => createHash("sha256").update(raw).digest("hex");
const request: DescribeRequest = {
  operation: "describe",
  source: "model M {}",
  include_variables: true,
  filters: {scenarios: ["S"], properties: []},
};
const query: Query = {scenario: "S", property: "P", kind: "temporal", expectation: "holds"};
const report: Report = {
  kind: "description",
  description: {model: "M", queries: [query]},
  variables: ["position"],
  selection: {indices: [0], missing_combinations: "0", missing_examples: []},
};
const rawReply = (value: unknown) => JSON.stringify({ok: true, report: value});
function engine(raw: string, receipt?: string) {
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
  // @ts-expect-error Positional filters must fail both type checking and runtime admission.
  const positional: DescribeRequest = {...request, filters: [[], []]};
  await assert.rejects(describe(engine(rawReply(report)), positional, "unused", digest),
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
  const outcome = await describe(engine(raw, await digest(raw)), guarded, "unused", digest);
  assert.ok(outcome.status === "declared");
  assert.deepEqual(outcome.fairness_groups, [0]);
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
  const sourceOnly: DescribeRequest = {operation: "describe", source: request.source};
  const minimal: Report = {kind: "description", description: {model: "M", queries: []}};
  const valid = await describeReply(engine(rawReply(minimal)), sourceOnly, digest);
  assert.ok(valid.ok);
  assert.equal(valid.report.description.model, "M");
  const corrupt = JSON.stringify({ok: false, report: minimal});
  await assert.rejects(describeReply(engine(corrupt), sourceOnly, digest), /Invalid describe reply/);
  const duplicate = rawReply(minimal).replace('"model":"M"', '"model":"forged","model":"M"');
  await assert.rejects(describeReply(engine(duplicate), sourceOnly, digest), /Duplicate key/);
});

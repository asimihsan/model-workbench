import assert from "node:assert/strict";
import test from "node:test";
import { declaredChoices } from "../site/docs/_static/rollback-declarations.js";
import { maxSourceBytes, maxTraceBytes, readWorkspaceModel, savedWorkspaceTrace, workspaceCommand, workspaceFiles } from "../site/docs/_static/rollback-workspace.js";

const source = "model Rollback {}";
const defaults = {operation: "check", scenario: "reorderable", property: "ConvergedWhenQuiescent",
  alternative: "fifo", work: "25"};
const build = (options = {}, saved, model = source) => workspaceCommand({...defaults, ...options}, model, saved, 100);
const trace = JSON.stringify({payload: {source_sha256: "a".repeat(64), scenario: defaults.scenario,
  property: defaults.property}});
const checked = {outcome: "violation", trace, witness: {steps: []},
  selection: {scenario: defaults.scenario, property: defaults.property}};
const saved = savedWorkspaceTrace(build().request, checked, "a".repeat(64));

test("native and worker commands select the same investigation", () => {
  const check = build({work: "0"});
  assert.deepEqual(check.request, {operation: "check", source, scenario: defaults.scenario,
    property: defaults.property, options: {work_limit: "0"}});
  assert.deepEqual(check.args,
    ["check", "rollback.model", "--scenario", "reorderable", "--property", defaults.property,
      "--solver", "exhaustive", "--work-limit", "0", "--trace", "rollback.trace.json"]);
  const later = build({property: "Quiescent"}, saved);
  assert(!later.args.includes("--trace"));
  assert.equal(later.request.property, "Quiescent");
  const replay = build({operation: "replay"}, saved);
  assert.deepEqual(replay.request, {operation: "replay", source, trace, work_limit: "25"});
  assert.deepEqual(replay.args, ["replay", "rollback.model", "rollback.trace.json", "--work-limit", "25"]);
  const contrast = build({operation: "contrast", scenario: "ignored", property: "ignored"}, saved);
  assert.deepEqual(contrast.request, {operation: "contrast", source, mode: "behavior",
    baseline: defaults.scenario, alternative: "fifo", property: defaults.property,
    baseline_trace: trace, work_limit: "25"});
  assert.deepEqual(contrast.args, ["contrast", "rollback.model", "--mode", "behavior",
    "--baseline", "reorderable", "--alternative", "fifo", "--property", defaults.property,
    "--baseline-trace", "rollback.trace.json", "--work-limit", "25"]);
});

test("invalid shell tokens, oversize models, and stale sources fail before execution", () => {
  for (const value of ["", "-1", "00", "1e2", "101", "1; pwd", "9007199254740993", "9".repeat(17)]) {
    assert.throws(() => build({work: value}), /work limit/);
  }
  for (const value of ["--ad-hoc", "property name", "property;echo", "x".repeat(129)]) {
    assert.throws(() => build({property: value}), /identifier/);
  }
  assert.throws(() => build({}, undefined, "é".repeat(131073)), /256 KiB/);
  assert.throws(() => build({operation: "enumerate"}), /supported command/);
  assert.throws(() => build({operation: "contrast", alternative: "reorderable"}, saved), /different alternative/);
  for (const operation of ["replay", "contrast"]) {
    assert.throws(() => build({operation}), /save a trace/);
    assert.throws(() => build({operation}, saved, source + "\n"), /current model/);
  }
});

test("the workspace retains only a matching bounded counterexample or reachability trace", () => {
  assert.equal(savedWorkspaceTrace(build().request, {...checked, outcome: "cutoff"}), undefined);
  assert.equal(savedWorkspaceTrace(build().request, {...checked, trace: " ".repeat(maxTraceBytes + 1)}), undefined);
  assert.throws(() => savedWorkspaceTrace(build({scenario: "fifo"}).request, checked), /belong/);
  assert.throws(() => savedWorkspaceTrace(build().request, checked, "b".repeat(64)), /belong/);
});

test("import preserves UTF-8 bytes and bounds input before reading", async () => {
  const source = "\uFEFF// Δ\r\nmodel Rollback {}\r\n";
  const loaded = await readWorkspaceModel(new File([source], "user-file.model"));
  assert.deepEqual(loaded, {source, filename: "user-file.model"});
  assert.deepEqual(workspaceFiles("two words.model"), {model: "workspace.model", trace: "workspace.trace.json"});
  assert.deepEqual(workspaceFiles("-bad.model"), {model: "workspace.model", trace: "workspace.trace.json"});
  const custom = workspaceCommand(defaults, source, undefined, 100, loaded.filename);
  assert.equal(custom.request.source, source);
  assert.equal(custom.args[1], "user-file.model");
  assert.equal(custom.args.at(-1), "user-file.trace.json");
  await assert.rejects(readWorkspaceModel({size: maxSourceBytes + 1, arrayBuffer() {
    assert.fail("oversized file was read");
  }}), /256 KiB/);
  await assert.rejects(readWorkspaceModel(new File([new Uint8Array([255])], "invalid.model")), /UTF-8/);
});

test("declarations retain only authored scenario-property pairs in order", () => {
  const describe = queries => ({kind: "description", description: {queries}});
  const input = [
    {scenario: "Open", property: "CanFinish"},
    {scenario: "Paused", property: "NoUnexpectedDelivery"},
    {scenario: "Open", property: "NoUnexpectedDelivery"},
  ];
  const choices = declaredChoices(describe(input));
  assert.deepEqual([...choices.keys()], ["Open", "Paused"]);
  assert.deepEqual([...choices.get("Open")], ["CanFinish", "NoUnexpectedDelivery"]);
  assert.deepEqual([...choices.get("Paused")], ["NoUnexpectedDelivery"]);
  assert.equal(declaredChoices({kind: "check", description: {queries: input}}), undefined);
  assert.equal(declaredChoices(describe([{scenario: 12, property: "Property"}])), undefined);
  assert.equal(declaredChoices(describe([{scenario: "a; echo", property: "Property"}])), undefined);
  assert.equal(declaredChoices(describe(Array(513).fill(input[0]))), undefined);
});

test("guided coverage checks the selected instance and u64 counter bounds", async () => {
  const {coverageSummary} = await import("../site/docs/_static/rollback-coverage.js");
  const {workspaceSourceDigest} = await import("../site/docs/_static/rollback-workspace.js");
  const condition = "Quiescent implies running == intent";
  const request = {source: condition, scenario: "fifo", property: defaults.property, work_limit: "2000"};
  const delivery = {action:"deliver", finding:"changing", named:"3", changing:"3"};
  const report = {kind:"invariant_coverage_v1", scenario:"fifo", property:defaults.property,
    work_limit:"2000", work:"1238", states:"6", verdict:"holds", source_sha256:await workspaceSourceDigest(condition),
    branches:{status:"observed", exhaustive:true, sites:[{start:0, end:condition.length,
      kind:"implication", entered:[true,true]}]},
    actions:{exhaustive:true, initialized_instances:"1", rows:[delivery]}};
  assert.match(await coverageSummary(request, report, true), /both false and true/);
  for (const initialized_instances of ["0", "2", "01", 1]) {
    await assert.rejects(coverageSummary(request, {...report, actions:{...report.actions, initialized_instances}}, true));
  }
  for (const named of ["18446744073709551616", "03", "2", 3]) {
    delivery.named = named;
    await assert.rejects(coverageSummary(request, report, true));
  }
});

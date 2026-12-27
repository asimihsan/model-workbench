// SPDX-License-Identifier: MPL-2.0
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const [enginePath, modelPath, workLimit] = process.argv.slice(2);
assert(
  enginePath && modelPath && /^[1-9][0-9]*$/.test(workLimit ?? ""),
  "usage: node screen.cjs ENGINE_JS MODEL WORK_LIMIT",
);
const engine = require(path.resolve(enginePath));
const wasmPath = path.join(path.dirname(enginePath), "engine_bg.wasm");
engine.initSync({ module: fs.readFileSync(wasmPath) });

function execute(request) {
  const response = JSON.parse(engine.execute(JSON.stringify(request)));
  assert(response.ok, JSON.stringify(response.error));
  return response.report;
}

const source = fs.readFileSync(modelPath, "utf8");
const cases = [...source.matchAll(/^[ \t]*(?:check|find reachable) (\w+) in (\w+) expect (\w+)$/gm)];
assert(cases.length > 0, "No declared queries");
for (const [, property, scenario, expected] of cases) {
  const report = execute({
    operation: "check",
    source,
    property,
    scenario,
    options: { work_limit: workLimit },
  });
  const { outcome, stats, trace } = report;
  if (outcome !== "cutoff") assert.equal(outcome, expected, scenario + "/" + property);
  let witnessSteps = null;
  if (outcome === "violation" || outcome === "found") {
    assert(trace, "A witness outcome requires a trace");
    witnessSteps = execute({ operation: "replay", source, trace }).witness.steps.length;
  }
  process.stdout.write(JSON.stringify({
    scenario,
    property,
    expected,
    outcome,
    states: stats.states,
    named_edges: stats.named_edges,
    work: stats.work,
    witness_steps: witnessSteps,
  }) + "\n");
}

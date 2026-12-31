// Track every entry point, including feature-gated variants. An entry names
// a WebMCP tool or records the missing workflow for the next product change.
import assert from "node:assert/strict";
import test from "node:test";
import {readFile} from "node:fs/promises";

import {stagedModule} from "./staged-web-runtime.mjs";
const {install} = await stagedModule("webmcp.js");

const inventory = [
  // CLI variants, browser wire variants, tool, remaining scope
  ["", "Describe", "describe", ""],
  ["Check", "Check", "check", "storage selection"],
  ["Contrast", "Contrast", "contrast", ""],
  ["Replay", "Replay", "replay", ""],
  ["", "ShortenLoop", "shorten_loop", ""],
  ["", "ReplayDiagram", "replay_diagram", "custom diagram styles"],
  ["VerifiedCheck OwnedCheck ReplayProof", "CheckVerified CheckPinned", "check_verified", "proof files and independent proof replay"],
  ["Quality", "InvariantCoverage", "invariant_coverage", "manifest expectations and trigger coverage"],
  ["InspectProperty", "InspectProperty", "inspect_property", ""],
  ["", "InspectReduction", "inspect_reduction", ""],
  ["", "PendingCoverage", "pending_coverage", "multiple response clauses"],
  ["CheckAll VerifiedBatch", "StudySafetyBatch", "check_all", "concurrent scheduling"],
  ["ReducedCheck", "CheckReducedSafety", "check_reduced_safety", "cache controls and binding overrides"],
  ["ReducedBatch", "", "", "reduced batch"],
  ["", "InspectFairness", "inspect_fairness", ""],
  ["Fairness", "CompareFairness", "compare_fairness", ""],
  ["", "RelaxFairness", "relax_fairness", "pairs exceeding the tool output limit"],
  ["", "Continuation", "continuation_choices", ""],
  ["", "", "continuation_check", ""],
  ["CheckRecording", "CheckRecording", "check_recording", ""],
  ["", "RecordingResponse", "recording_response", ""],
  ["", "RecordingContinuation", "recording_continuation", ""],
  ["Bundle", "ResolveBundle", "resolve_bundle", "original file spans"],
  ["Compare", "", "compare_scenarios", "full unbound inventory and inputs for failed checks"],
  ["CompareRuns Sensitivity", "", "", "saved reports and sensitivity"],
  ["Refine ReplayRefinement", "", "", "refinement and replay"],
  ["Enumerate Review", "", "", "enumeration and review exports"],
  ["Help Version Skill", "", "", "reference, provenance and developer integration"]
];

async function variants(file, name) {
  const rust = await readFile(new URL("../"+file, import.meta.url),"utf8");
  const body = rust.split("enum "+name+" {")[1].split("\n}")[0];
  const names = [];
  for (const line of body.split("\n")) {
    if (!line.trim() || line.trimStart().startsWith("//") || line.startsWith("    #[") ||
        line.startsWith("        ") || line === "    },") continue;
    const match = /^    (\w+)\s*(?:\(.*\),|\{|(?: = .+)?,)$/.exec(line);
    assert(match, "Review dispatch syntax in "+file+" at "+line);
    names.push(match[1]);
  }
  return names.sort();
}

test("each CLI and browser dispatch variant has a tool or an explicit gap", async () => {
  const names = column => inventory.flatMap(row=>row[column].split(" ").filter(Boolean)).sort();
  assert.deepEqual(names(0),await variants("crates/cli/src/args.rs","Command"));
  assert.deepEqual(names(1),await variants("crates/workbench/src/wire.rs","Request"));
  const registered = [];
  globalThis.window = new EventTarget();
  await install({registerTool: tool => registered.push(tool.name)});
  assert.deepEqual(registered.sort(), names(2).map(name=>"model_workbench_"+name));
  const guide = await readFile(new URL("../crates/web/guide.md",import.meta.url),"utf8");
  assert.deepEqual(names(2), Array.from(guide.matchAll(/^- `model_workbench_(\w+)`/gm), m=>m[1]).sort());
  for (const [,,tool,gap] of inventory) assert(tool || gap);
});

test("registered decimal budgets match request admission at the work cap", async () => {
  globalThis.window = new EventTarget();
  const tools = new Map();
  await install({registerTool: tool => tools.set(tool.name, tool)});
  const query = {source:"model Test {}",scenario:"A",property:"B"};
  const signal = AbortSignal.abort();
  const previousWorker = globalThis.Worker;
  let workers = 0;
  globalThis.Worker = class { constructor() { workers++; } };
  try {
    for (const [name, key, args] of [
      ["check","work_limit",query],
      ["replay","guard_work_limit",{source:query.source,trace:"{}",work_limit:"1",explain_fairness:true}],
      ["inspect_reduction","analysis_work_limit",{...query,work_limit:"1"}],
    ]) {
      const tool = tools.get("model_workbench_"+name);
      const pattern = new RegExp(tool.inputSchema.properties[key].pattern);
      for (const value of ["0","1","999999","1000000","4999999","5000000","5000001",
          "9999999","50000000","00","5\n","5\r","5\u2028","+1","-1",1]) {
        const accepted = typeof value === "string" && /^(?:0|[1-9][0-9]*)(?![\s\S])/.test(value)
          && Number(value) <= 5000000;
        const label = `${name} ${key} ${JSON.stringify(value)}`;
        assert.equal(typeof value === "string" && pattern.test(value), accepted, label);
        const result = await tool.execute({...args,[key]:value},{signal});
        assert.equal(result.status, accepted ? "cancelled" : "invalid_input", label);
      }
    }
    assert.equal(workers,0);
  } finally {
    globalThis.Worker = previousWorker;
  }
});

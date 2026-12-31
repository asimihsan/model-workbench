// Track every entry point, including feature-gated variants. An entry names
// a WebMCP tool or records the missing workflow for the next product change.
import assert from "node:assert/strict";
import test from "node:test";
import {readFile} from "node:fs/promises";

import {install} from "../crates/web/public/webmcp.js";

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
  ["CheckAll VerifiedBatch", "", "check_all", "scheduling and sharing"],
  ["ReducedCheck", "CheckReducedSafety", "check_reduced_safety", "cache controls and binding overrides"],
  ["ReducedBatch", "StudySafetyBatch", "", "shared study and reduced batch"],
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

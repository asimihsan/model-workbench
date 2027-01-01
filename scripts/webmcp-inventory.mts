// A row names the equivalent WebMCP tool or the remaining product work.
import assert from "node:assert/strict";

type Mapping = readonly [cli: string, wire: string, tool: string, gap: string];

export const inventory: readonly Mapping[] = [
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
  ["Capabilities Version Skill", "", "", "reference, provenance and developer integration"]
];

const columns = {cli: 0, wire: 1, tool: 2} as const;
type Domain = keyof typeof columns;

export function mappedNames(domain: Domain, rows = inventory) {
  return rows.flatMap(row => row[columns[domain]].split(" ").filter(Boolean)).sort();
}

export function verifyMappings(expected: Partial<Record<Domain, readonly string[]>>, rows = inventory) {
  for (const key of Object.keys(expected)) {
    assert(Object.hasOwn(columns, key), `unknown inventory domain: ${key}`);
  }
  for (const domain of ["cli", "wire", "tool"] as const) {
    const names = expected[domain];
    if (names) assert.deepEqual(mappedNames(domain, rows), [...names].sort(), `${domain} mappings`);
  }
  for (const [cli, wire, tool, gap] of rows) {
    assert(tool || gap.trim(), `unclassified tool gap for ${cli || wire}`);
  }
}

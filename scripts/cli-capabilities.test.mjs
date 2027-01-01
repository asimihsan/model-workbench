import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {join} from "node:path";
import test from "node:test";

import {inventory, verifyMappings} from "./webmcp-inventory.mts";

const reviewOptions = [
  "--operation-recording", "--property", "--recording", "--scenario", "--temporal-comparison", "--work-limit",
];

// Independent release expectations. The executable does not read these.
const coveredOptions = {
  bundle: () => [],
  enumerate: () => ["--after", "--limit", "--out-dir", "--property", "--scenario", "--solver", "--work-limit"],
  quality: () => ["--work-limit"],
  "compare-runs": () => [],
  compare: () => ["--property", "--scenario", "--trace-dir", "--work-limit"],
  check: (full, shared) => sorted([
    "--ad-hoc", "--all", "--canonical-keys", "--caption", "--declared-or-ad-hoc",
    "--derived-model", "--diagram-detail", "--diagram-style", "--execution", "--generation",
    "--instance", "--instance-out", "--jobs", "--json", "--json-v1", "--lane", "--mermaid",
    "--progress", "--property", "--quality", "--replace-trace", "--scenario", "--solver",
    "--trace", "--trace-dir", "--verdict-words", "--work-limit",
    ...(full ? ["--proof-out", "--proof-work-limit", ...reductionCheckOptions] : []),
    ...(shared ? ["--share-safety"] : []),
  ]),
  "inspect-property": full => sorted([
    "--influence", "--json", "--property", "--scenario", "--work-limit",
    ...(full ? ["--analysis-work-limit", "--explain-search", "--symmetry-class"] : []),
  ]),
  contrast: () => [
    "--ad-hoc", "--alternative", "--baseline", "--baseline-trace", "--caption", "--derived-model",
    "--diagram-style", "--instance", "--json", "--lane", "--loop-limit", "--mermaid", "--mode",
    "--observe", "--pair-limit", "--prefix-limit", "--property", "--trace-dir", "--value-limit",
    "--work-limit",
  ],
  fairness: () => [
    "--instance", "--json", "--property", "--relax", "--reuse-graph", "--scenario", "--setting",
    "--trace-dir", "--work-limit",
  ],
  sensitivity: () => [
    "--activation-invariant", "--cell-work-limit", "--events", "--jobs", "--json", "--json-v1",
    "--mutate-effects", "--pairs", "--progress", "--property", "--rules", "--scenario", "--subsets",
    "--sweep", "--trace-dir", "--value", "--work-limit",
  ],
  refine: () => [
    "--abstract-property", "--abstract-scenario", "--evidence-dir", "--json",
    "--property", "--scenario", "--work-limit",
  ],
  "replay-proof": () => ["--json", "--phase", "--property", "--scenario", "--work-limit"],
  "replay-refinement": () => ["--work-limit"],
  "check-recording": () => [
    "--explain-path", "--json", "--mapping", "--operation-mapping", "--recording", "--scenario", "--work-limit",
  ],
  "review draft": () => reviewOptions,
  "review inventory": () => reviewOptions,
  "review verify": () => ["--json", ...reviewOptions],
  "skill show": () => [],
  "skill write": () => ["--check", "--force"],
  replay: () => [
    "--caption", "--diagram-detail", "--diagram-style", "--explain-fairness", "--explain-guards",
    "--lane", "--mermaid", "--shorten-loop", "--work-limit",
  ],
};
const routes = [
  "Bundle", "Capabilities", "Check", "CheckAll", "CheckRecording", "Compare", "CompareRuns", "Contrast",
  "Enumerate", "Fairness", "InspectProperty", "OwnedCheck", "Quality", "ReducedBatch",
  "ReducedCheck", "Refine", "Replay", "ReplayProof", "ReplayRefinement", "Review", "Sensitivity",
  "Skill", "VerifiedBatch", "VerifiedCheck", "Version",
];
const sorted = items => [...items].sort();
const leafPaths = sorted(Object.keys(coveredOptions));
const profiles = {
  "no-default": [false, false],
  "no-default-shared": [false, true],
  shared: [true, true],
  default: [true, false],
};
const reductionCheckOptions = [
  "--analysis-work-limit", "--binding-strategy", "--empty-cache-limits", "--reduce-safety", "--symmetry-class",
];
const directory = process.env.WORKBENCH_CLI_CAPABILITY_DIR;
assert(directory, "run the check:cli-inventory task to collect all four native profiles");

async function readProfile(profile) {
  const lines = (await readFile(join(directory, `${profile}.log`), "utf8")).split(/\r?\n/);
  const prefix = "CLI_CAPABILITIES ";
  const reports = lines.filter(line => line.startsWith(prefix));
  assert.equal(reports.length, 1, `${profile}: expected one executable capability report`);
  return JSON.parse(reports[0].slice(prefix.length));
}

const data = await Promise.all(Object.keys(profiles).map(async name => [name, await readProfile(name)]));

function verifyProfile(name, report, revision) {
  assert.equal(report.schema, "model-workbench/cli-capabilities/v1");
  assert.equal(report.revision, revision, `${name}: stale CLI inventory revision`);
  const [full, shared] = profiles[name];
  assert.deepEqual(report.features, {
    "behavioral-reduction-study": full,
    "branch-coverage": full,
    "owned-structural-solver": full,
    "shared-safety-study": shared,
  }, `${name}: executable feature profile`);
  const expectedRoutes = full ? routes : routes.filter(route => !route.startsWith("Reduced"));
  assert.deepEqual(sorted(report.routes), expectedRoutes, `${name}: CLI routes`);
  const leaves = new Map();
  for (const leaf of report.leaves) {
    assert(!leaves.has(leaf.path), `duplicate CLI leaf ${leaf.path}`);
    assert.deepEqual(leaf.options, sorted(new Set(leaf.options)), `${leaf.path}: duplicate or unsorted flags`);
    assert(leaf.options.every(option => /^--[a-z][a-z0-9-]*$/.test(option)), `${leaf.path}: malformed option`);
    assert(!leaf.options.includes("--help"), `${leaf.path}: global help is not a leaf option`);
    assert.equal(leaf.available, full || leaf.path !== "replay-proof", `${name}: availability of ${leaf.path}`);
    leaves.set(leaf.path, leaf.options);
  }
  assert.deepEqual(sorted(leaves.keys()), leafPaths, `${name}: public CLI leaves`);
  for (const [path, options] of Object.entries(coveredOptions)) {
    assert.deepEqual(leaves.get(path), options(full, shared), `${name}: covered options for ${path}`);
  }
}

const revision = process.env.MODEL_WORKBENCH_REVISION;
assert(revision && !/[\r\n]/.test(revision), "a source revision is required to verify CLI inventories");

function verifyMatrix(matrix) {
  assert.deepEqual(sorted(matrix.map(([profile]) => profile)), sorted(Object.keys(profiles)));
  for (const [name, report] of matrix) verifyProfile(name, report, revision);
  verifyMappings({cli: sorted(new Set(matrix.flatMap(([, report]) => report.routes)))});
}

test("all native profiles agree with the independent CLI and WebMCP inventories", () => {
  assert.equal(leafPaths.length, 20);
  assert.equal(new Set(leafPaths.map(path => path.split(" ")[0])).size, 17);
  assert.equal(routes.length, 25);
  verifyMatrix(data);
});

test("agreement among stale or unstamped profiles is not checkout provenance", () => {
  for (const stamp of [`${revision}-obsolete`, null]) {
    const stale = data.map(([name, report]) => [name, {...report, revision: stamp}]);
    assert.throws(() => verifyMatrix(stale), /stale CLI inventory revision/);
  }
});

test("missing routes, duplicate leaves and disabled flags fail", () => {
  const [name, report] = data.find(([profile]) => profile === "no-default");
  assert.throws(() => verifyProfile(name, {...report, routes: report.routes.slice(1)}, revision), /CLI routes/);
  assert.throws(() => verifyProfile(name, {...report, leaves: [...report.leaves, report.leaves[0]]}, revision),
    /duplicate CLI leaf/);
  const extra = {path: "obsolete", available: true, options: []};
  assert.throws(() => verifyProfile(name, {...report, leaves: [...report.leaves, extra]}, revision),
    /public CLI leaves/);
  const invalid = structuredClone(report);
  const check = invalid.leaves.find(leaf => leaf.path === "check");
  check.options = sorted([...check.options, "--share-safety"]);
  assert.throws(() => verifyProfile(name, invalid, revision), /covered options for check/);
  check.options = check.options.filter(option => option !== "--share-safety" && option !== "--trace");
  assert.throws(() => verifyProfile(name, invalid, revision), /covered options for check/);
  const review = invalid.leaves.find(leaf => leaf.path === "review verify");
  check.options = report.leaves.find(leaf => leaf.path === "check").options;
  review.options = review.options.filter(option => option !== "--operation-recording");
  assert.throws(() => verifyProfile(name, invalid, revision), /covered options for review verify/);
  assert.throws(() => verifyMappings({cil: routes}), /unknown inventory domain: cil/);
  const unmapped = inventory.filter(row => row[0] !== "Bundle");
  assert.throws(() => verifyMappings({cli: routes}, unmapped), /cli mappings/);
});

import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {join} from "node:path";
import test from "node:test";

import {inventory, verifyMappings} from "./webmcp-inventory.mts";

const reviewOptions = [
  "--operation-recording", "--property", "--recording", "--scenario", "--temporal-comparison", "--work-limit",
];

// Independent release expectations. The executable does not read these.
const coveredOptions: Record<string, (full: boolean, shared: boolean) => string[]> = {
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
const sorted = (items: Iterable<string>) => [...items].sort();
const leafPaths = sorted(Object.keys(coveredOptions));
const profiles = new Map<string, readonly [full: boolean, shared: boolean]>([
  ["no-default", [false, false]],
  ["no-default-shared", [false, true]],
  ["shared", [true, true]],
  ["default", [true, false]],
]);
const reductionCheckOptions = [
  "--analysis-work-limit", "--binding-strategy", "--empty-cache-limits", "--reduce-safety", "--symmetry-class",
];
const directory = process.env["WORKBENCH_CLI_CAPABILITY_DIR"];
assert(directory, "run the check:cli-inventory task to collect all four native profiles");

function stringList(value: unknown): value is string[] {
  return Array.isArray(value) && value.every(item => typeof item === "string");
}

function readCapabilityReport(raw: string) {
  const value: unknown = JSON.parse(raw);
  assert(value && typeof value === "object" && !Array.isArray(value), "expected a CLI capability report");
  assert.deepEqual(Object.keys(value).sort(), ["features", "leaves", "revision", "routes", "schema"],
    "unexpected CLI capability report fields");
  assert("schema" in value && typeof value.schema === "string", "missing CLI capability schema");
  assert("revision" in value && (typeof value.revision === "string" || value.revision === null),
    "invalid CLI capability revision");
  assert("features" in value && value.features && typeof value.features === "object" &&
    !Array.isArray(value.features), "invalid CLI features");
  assert("routes" in value && stringList(value.routes), "invalid CLI routes");
  assert("leaves" in value && Array.isArray(value.leaves), "invalid CLI leaves");
  const leaves = value.leaves.map((leaf: unknown) => {
    assert(leaf && typeof leaf === "object" && !Array.isArray(leaf), "invalid CLI leaf");
    assert.deepEqual(Object.keys(leaf).sort(), ["available", "options", "path"], "unexpected CLI leaf fields");
    assert("available" in leaf && typeof leaf.available === "boolean", "invalid CLI availability");
    assert("path" in leaf && typeof leaf.path === "string", "invalid CLI leaf path");
    assert("options" in leaf && stringList(leaf.options), "invalid CLI options");
    return {available: leaf.available, path: leaf.path, options: leaf.options};
  });
  return {schema: value.schema, revision: value.revision, features: value.features, routes: value.routes, leaves};
}

type Report = ReturnType<typeof readCapabilityReport>;
type Matrix = readonly (readonly [name: string, report: Report])[];

async function readProfile(profile: string, inventoryDirectory: string) {
  const lines = (await readFile(join(inventoryDirectory, `${profile}.log`), "utf8")).split(/\r?\n/);
  const prefix = "CLI_CAPABILITIES ";
  const reports = lines.filter(line => line.startsWith(prefix));
  const [report] = reports;
  assert(reports.length === 1 && report, `${profile}: expected one executable capability report`);
  return readCapabilityReport(report.slice(prefix.length));
}

const data: Matrix = await Promise.all([...profiles.keys()].map(async name =>
  [name, await readProfile(name, directory)] as const));

function verifyProfile(name: string, report: Report, revision: string) {
  assert.equal(report.schema, "model-workbench/cli-capabilities/v1");
  assert.equal(report.revision, revision, `${name}: stale CLI inventory revision`);
  const profile = profiles.get(name);
  assert(profile, `unknown CLI build profile: ${name}`);
  const [full, shared] = profile;
  assert.deepEqual(report.features, {
    "behavioral-reduction-study": full,
    "branch-coverage": full,
    "owned-structural-solver": full,
    "shared-safety-study": shared,
  }, `${name}: executable feature profile`);
  const expectedRoutes = full ? routes : routes.filter(route => !route.startsWith("Reduced"));
  assert.deepEqual(sorted(report.routes), expectedRoutes, `${name}: CLI routes`);
  const leaves = new Map<string, readonly string[]>();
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

const revision = process.env["MODEL_WORKBENCH_REVISION"];
assert(revision && !/[\r\n]/.test(revision), "a source revision is required to verify CLI inventories");

function verifyMatrix(matrix: Matrix, expectedRevision: string) {
  assert.deepEqual(sorted(matrix.map(([profile]) => profile)), sorted(profiles.keys()));
  for (const [name, report] of matrix) verifyProfile(name, report, expectedRevision);
  verifyMappings({cli: sorted(new Set(matrix.flatMap(([, report]) => report.routes)))});
}

test("all native profiles agree with the independent CLI and WebMCP inventories", () => {
  assert.equal(leafPaths.length, 20);
  assert.equal(new Set(leafPaths.map(path => path.split(" ")[0])).size, 17);
  assert.equal(routes.length, 25);
  verifyMatrix(data, revision);
});

test("agreement among stale or unstamped profiles is not checkout provenance", () => {
  for (const stamp of [`${revision}-obsolete`, null]) {
    const stale = data.map(([name, report]) => [name, {...report, revision: stamp}] as const);
    assert.throws(() => verifyMatrix(stale, revision), /stale CLI inventory revision/);
  }
});

test("missing routes, duplicate leaves and disabled flags fail", () => {
  const build = data.find(([profile]) => profile === "no-default");
  assert(build);
  const [name, report] = build;
  const [first] = report.leaves;
  assert(first);
  assert.throws(() => verifyProfile(name, {...report, routes: report.routes.slice(1)}, revision), /CLI routes/);
  assert.throws(() => verifyProfile(name, {...report, leaves: [...report.leaves, first]}, revision),
    /duplicate CLI leaf/);
  const extra = {path: "obsolete", available: true, options: []};
  assert.throws(() => verifyProfile(name, {...report, leaves: [...report.leaves, extra]}, revision),
    /public CLI leaves/);
  const invalid = structuredClone(report);
  const check = invalid.leaves.find(leaf => leaf.path === "check");
  assert(check);
  check.options = sorted([...check.options, "--share-safety"]);
  assert.throws(() => verifyProfile(name, invalid, revision), /covered options for check/);
  check.options = check.options.filter(option => option !== "--share-safety" && option !== "--trace");
  assert.throws(() => verifyProfile(name, invalid, revision), /covered options for check/);
  const review = invalid.leaves.find(leaf => leaf.path === "review verify");
  const originalCheck = report.leaves.find(leaf => leaf.path === "check");
  assert(originalCheck && review);
  check.options = originalCheck.options;
  review.options = review.options.filter(option => option !== "--operation-recording");
  assert.throws(() => verifyProfile(name, invalid, revision), /covered options for review verify/);
  const {options, ...otherFields} = first;
  const misspelled = {...report, leaves: [{...otherFields, optoins: options}]};
  assert.throws(() => readCapabilityReport(JSON.stringify(misspelled)), /unexpected CLI leaf fields/);
  const unmapped = inventory.filter(row => row[0] !== "Bundle");
  assert.throws(() => verifyMappings({cli: routes}, unmapped), /cli mappings/);
});

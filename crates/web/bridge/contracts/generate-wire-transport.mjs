import assert from "node:assert/strict";
import {readFile, writeFile} from "node:fs/promises";
import {join} from "node:path";
import standalone from "ajv/dist/standalone/index.js";
import {compile} from "json-schema-to-typescript";
import {projectSchema, strictCompiler} from "./project-schema.mjs";

const [output, ...other] = process.argv.slice(2);
assert.ok(output && !other.length, "Usage: generate-wire-transport.mjs OUTPUT_DIRECTORY");
const roots = [
  {root: "study-batch-report", type: "StudyBatchReport"},
  {root: "study-batch-reply", type: "StudyBatchReply", native: "WireReply"},
  {root: "study-batch-request", type: "StudyBatchRequest", validator: "validate-study-request"},
  {root: "wire-reply", type: "WireReply", validator: "validate-wire-reply"},
  {root: "bundle-request", type: "BundleRequest", validator: "validate-bundle-request"},
  {root: "bundle-reply", type: "BundleReply", native: "WireReply", validator: "validate-bundle-reply"},
  {root: "check-request", type: "CheckRequest", validator: "validate-check-request"},
  {root: "ordinary-check-reply", type: "OrdinaryCheckReply", native: "WireReply", validator: "validate-ordinary-check-reply"},
  {root: "verified-check-reply", type: "VerifiedCheckReply", native: "WireReply", validator: "validate-verified-check-reply"},
  {root: "continuation-request", type: "ContinuationRequest", validator: "validate-continuation-request"},
  {root: "continuation-reply", type: "ContinuationReply", native: "WireReply", validator: "validate-continuation-reply"},
  {root: "contrast-request", type: "ContrastRequest", validator: "validate-contrast-request"},
  {root: "contrast-reply", type: "ContrastReply", native: "WireReply", validator: "validate-contrast-reply"},
  {root: "fairness-request", type: "FairnessRequest", validator: "validate-fairness-request"},
  {root: "fairness-comparison-reply", type: "FairnessComparisonReply", native: "WireReply", validator: "validate-fairness-comparison-reply"},
  {root: "fairness-inspection-reply", type: "FairnessInspectionReply", native: "WireReply", validator: "validate-fairness-inspection-reply"},
  {root: "fairness-relaxation-reply", type: "FairnessRelaxationReply", native: "WireReply", validator: "validate-fairness-relaxation-reply"},
  {root: "describe-request", type: "DescribeRequest", validator: "validate-describe-request"},
  {root: "describe-reply", type: "DescribeReply", native: "WireReply", validator: "validate-describe-reply"},
  {root: "observation-request", type: "ObservationRequest", validator: "validate-observation-request"},
  {root: "invariant-coverage-reply", type: "InvariantCoverageReply", native: "WireReply", validator: "validate-invariant-coverage-reply"},
  {root: "pending-coverage-reply", type: "PendingCoverageReply", native: "WireReply", validator: "validate-pending-coverage-reply"},
  {root: "property-influence-reply", type: "PropertyInfluenceReply", native: "WireReply", validator: "validate-property-influence-reply"},
  {root: "recording-request", type: "RecordingRequest", validator: "validate-recording-request"},
  {root: "recording-check-reply", type: "RecordingCheckReply", native: "WireReply", validator: "validate-recording-check-reply"},
  {root: "recording-response-reply", type: "RecordingResponseReply", native: "WireReply", validator: "validate-recording-response-reply"},
  {root: "recording-continuation-reply", type: "RecordingContinuationReply", native: "WireReply", validator: "validate-recording-continuation-reply"},
  {root: "reduction-request", type: "ReductionRequest", validator: "validate-reduction-request"},
  {root: "reduction-plan-reply", type: "ReductionPlanReply", native: "WireReply", validator: "validate-reduction-plan-reply"},
  {root: "reduced-check-reply", type: "ReducedCheckReply", native: "WireReply", validator: "validate-reduced-check-reply"},
  {root: "replay-request", type: "ReplayRequest", validator: "validate-replay-request"},
  {root: "replay-reply", type: "ReplayReply", native: "WireReply", validator: "validate-replay-reply"},
  {root: "replay-diagram-reply", type: "ReplayDiagramReply", native: "WireReply", validator: "validate-replay-diagram-reply"},
  {root: "shorten-loop-reply", type: "ShortenLoopReply", native: "WireReply", validator: "validate-shorten-loop-reply"},
];
for (const {root, type, validator, native = type} of roots) {
  const raw = JSON.parse(await readFile(join(output, `${root}.json`), "utf8"));
  if (root === "describe-request") {
    const field = "x-workbench-presentation-flags";
    const flags = raw[field];
    assert.ok(Array.isArray(flags) && flags.length > 0 &&
      new Set(flags).size === flags.length && flags.every(flag => typeof flag === "string"),
    "expected unique Describe presentation fields");
    delete raw[field];
    await writeFile(join(output, "describe-policy.mts"),
      `import type {DescribeRequest} from "./describe-request.mjs";
` +
      `export const presentationFlags = ${JSON.stringify(flags)} as const satisfies readonly (keyof DescribeRequest)[];
`,
      {flag: "wx"});
  }
  if (root === "bundle-request") {
    const field = "x-workbench-presentation-policy";
    const policy = raw[field];
    assert.deepEqual(Object.keys(policy ?? {}), ["resolve_bundle"]);
    assert.equal(typeof policy.resolve_bundle, "boolean");
    delete raw[field];
    await writeFile(join(output, "bundle-policy.mts"),
      `export const bundlePresentation = ${JSON.stringify(policy.resolve_bundle)};
`, {flag:"wx"});
  }
  if (root === "check-request") {
    const field = "x-workbench-presentation-policy";
    const policy = raw[field];
    assert.ok(policy && typeof policy === "object", "expected the check presentation policy");
    assert.ok(Array.isArray(policy.check) && policy.check.length > 0 &&
      new Set(policy.check).size === policy.check.length && policy.check.every(flag => typeof flag === "string"));
    assert.equal(typeof policy.check_pinned, "boolean");
    assert.equal(typeof policy.check_verified, "boolean");
    delete raw[field];
    await writeFile(join(output, "check-policy.mts"),
      `import type {CheckRequest} from "./check-request.mjs";
` +
      `type Flags = keyof Extract<CheckRequest, {operation:"check"}>;
` +
      `export const checkPolicy = ${JSON.stringify(policy)} as const satisfies Readonly<Record<CheckRequest["operation"], boolean | readonly Flags[]>>;
`,
      {flag: "wx"});
  }
  if (root === "continuation-request") {
    const field = "x-workbench-presentation-policy";
    const policy = raw[field];
    assert.deepEqual(Object.keys(policy ?? {}), ["continuation"]);
    assert.equal(typeof policy.continuation, "boolean");
    delete raw[field];
    await writeFile(join(output, "continuation-policy.mts"),
      `export const continuationPresentation = ${JSON.stringify(policy.continuation)};
`, {flag: "wx"});
  }
  if (root === "contrast-request") {
    const field = "x-workbench-presentation-policy";
    const policy = raw[field];
    assert.deepEqual(Object.keys(policy ?? {}), ["contrast"]);
    assert.equal(typeof policy.contrast, "boolean");
    delete raw[field];
    await writeFile(join(output, "contrast-policy.mts"),
      `export const contrastPresentation = ${JSON.stringify(policy.contrast)};\n`, {flag: "wx"});
  }
  if (root === "fairness-request") {
    const field = "x-workbench-presentation-policy";
    const policy = raw[field];
    assert.deepEqual(Object.keys(policy ?? {}).sort(), ["compare_fairness", "inspect_fairness", "relax_fairness"]);
    assert.ok(Object.values(policy).every(required => typeof required === "boolean"));
    delete raw[field];
    await writeFile(join(output, "fairness-policy.mts"),
      `import type {FairnessRequest} from "./fairness-request.mjs";
` +
      `export const fairnessPolicy = ${JSON.stringify(policy)} as const satisfies Readonly<Record<FairnessRequest["operation"], boolean>>;
`,
      {flag: "wx"});
  }
  if (root === "observation-request") {
    const field = "x-workbench-presentation-policy";
    const policy = raw[field];
    assert.deepEqual(Object.keys(policy ?? {}).sort(), ["inspect_property", "invariant_coverage", "pending_coverage"]);
    assert.ok(Object.values(policy).every(required => typeof required === "boolean"));
    delete raw[field];
    await writeFile(join(output, "observation-policy.mts"),
      `import type {ObservationRequest} from "./observation-request.mjs";
` +
      `export const observationPolicy = ${JSON.stringify(policy)} as const satisfies Readonly<Record<ObservationRequest["operation"], boolean>>;
`,
      {flag: "wx"});
  }
  if (root === "recording-request") {
    const field = "x-workbench-presentation-policy";
    const policy = raw[field];
    assert.deepEqual(Object.keys(policy ?? {}).sort(), ["check_recording", "recording_continuation", "recording_response"]);
    assert.ok(Object.values(policy).every(required => typeof required === "boolean"));
    delete raw[field];
    await writeFile(join(output, "recording-policy.mts"),
      `import type {RecordingRequest} from "./recording-request.mjs";
` +
      `export const recordingPolicy = ${JSON.stringify(policy)} as const satisfies Readonly<Record<RecordingRequest["operation"], boolean>>;
`,
      {flag: "wx"});
  }
  if (root === "reduction-request") {
    const field = "x-workbench-presentation-policy";
    const policy = raw[field];
    assert.deepEqual(Object.keys(policy ?? {}).sort(), ["check_reduced_safety", "inspect_reduction"]);
    assert.ok(Object.values(policy).every(required => typeof required === "boolean"));
    delete raw[field];
    await writeFile(join(output, "reduction-policy.mts"),
      `import type {ReductionRequest} from "./reduction-request.mjs";
` +
      `export const reductionPolicy = ${JSON.stringify(policy)} as const satisfies Readonly<Record<ReductionRequest["operation"], boolean>>;
`,
      {flag: "wx"});
  }
  if (root === "replay-request") {
    const field = "x-workbench-presentation-policy";
    const policy = raw[field];
    assert.ok(policy && typeof policy === "object", "expected replay presentation policy");
    assert.ok(Array.isArray(policy.replay) && policy.replay.length === 1 &&
      policy.replay.every(flag => typeof flag === "string"));
    assert.equal(typeof policy.replay_diagram, "boolean");
    assert.equal(typeof policy.shorten_loop, "boolean");
    delete raw[field];
    await writeFile(join(output, "replay-policy.mts"),
      `import type {ReplayRequest} from "./replay-request.mjs";\n` +
      `type Flags = keyof Extract<ReplayRequest, {operation:"replay"}>;\n` +
      `export const replayPolicy = ${JSON.stringify(policy)} as const satisfies Readonly<Record<ReplayRequest["operation"], boolean | readonly Flags[]>>;\n`,
      {flag: "wx"});
  }
  const schema = projectSchema(raw, {target: "wasm32"});
  assert.equal(schema.title, native, `unexpected ${root} declaration name`);
  schema.title = type;
  await writeFile(join(output, `${root}.d.mts`),
    await compile(schema, type, {$refOptions: {resolve: {external: false}}}), {flag: "wx"});
  if (validator) {
    const compiler = strictCompiler({code: {source: true, esm: true}});
    const source = standalone(compiler, compiler.compile(schema));
    assert.ok(!/\brequire\(|^import\s/m.test(source), `${root} validator requires a runtime dependency`);
    await writeFile(join(output, `${validator}.mjs`), source, {flag: "wx"});
    await writeFile(join(output, `${validator}.d.mts`),
      `import type {${type}} from "./${root}.mjs";\nexport default function validate(value: unknown): value is ${type};\n`,
      {flag: "wx"});
  }
}


const specialRoots = new Map([
  ["wire-study-safety-batch-request", "study-batch-request"],
  ["wire-study-safety-batch-v1", "study-batch-reply"],
]);
const operations = JSON.parse(await readFile(join(output, "wire-operation-roots.json"), "utf8"));
assert.ok(Array.isArray(operations) && operations.length > 0, "Missing portable operation inventory");

const imports = new Map();
const wireTypes = new Map(roots.map(({root, type}) => [root, type]));
function importFor(catalogRoot) {
  assert.match(catalogRoot, /^wire-[a-z0-9-]+$/);
  const root = specialRoots.get(catalogRoot) ?? catalogRoot.slice("wire-".length);
  const type = wireTypes.get(root);
  assert.ok(type, `Wire operation root has no transport declaration: ${catalogRoot}`);
  imports.set(root, type);
  return type;
}

const entries = new Map();
for (const {name, request_root, reply_root} of operations) {
  assert.match(name, /^[a-z][a-z0-9_]*$/);
  assert.ok(!entries.has(name), `Duplicate operation: ${name}`);
  const request = importFor(request_root);
  const reply = importFor(reply_root);
  entries.set(name, `  ${JSON.stringify(name)}: {request: RequestOf<${request}, ${JSON.stringify(name)}>; reply: ${reply}};`);
}
assert.deepEqual([...imports.keys()].sort(),
  roots.map(({root}) => root).filter(root => !["wire-reply", "study-batch-report"].includes(root)).sort(),
  "Unmapped wire transport declarations");
await writeFile(join(output, "wire-operation-map.d.mts"), [
  ...Array.from(imports, ([root, type]) => `import type {${type}} from "./${root}.mjs";`),
  "type RequestOf<T extends {operation: string}, Name extends T[\"operation\"]> = Extract<T, {operation: Name}>;",
  "export interface WireOperationMap {",
  ...entries.values(),
  "}",
  "",
].join("\n"), {flag: "wx"});

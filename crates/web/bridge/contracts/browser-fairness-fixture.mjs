// Served as a same-origin ES module alongside a complete engine package.
const source = "model Delivery { var done: Bool init { not done } action finish() when not done { done := true } temporal P = always(true implies eventually(done)) scenario S {} scenario T {} check P in S check P in T }";
const request = {operation: "relax_fairness", source, scenario: "S", property: "P", work_limit: "0"};
const require = (test, message) => { if (!test) throw new Error(message); };

async function checkWorkbenchPolicy(engine, select) {
  const {install} = await import("./webmcp.js");
  const registered = new Map();
  await install({registerTool: tool => registered.set(tool.name, tool)});
  const relaxation = registered.get("model_workbench_relax_fairness");
  const aggregate = registered.get("model_workbench_compare_scenarios");
  require(relaxation.inputSchema.properties.work_limit.type === "string", "advertised allowance type");
  const pattern = new RegExp(relaxation.inputSchema.properties.work_limit.pattern);
  const NativeWorker = globalThis.Worker;
  let workers = 0;
  globalThis.Worker = class CountedWorker extends NativeWorker {
    constructor(...args) {
      super(...args);
      workers++;
    }
  };
  try {
    const args = {source, scenario: "S", property: "P", work_limit: "0"};
    for (const [work_limit, engineAccepts, status] of [
      ["0", true, "incomplete"], ["4999999", true, "compared"], ["5000000", true, "compared"],
      ["5000001", true, "invalid_input"], ["18446744073709551615", true, "invalid_input"],
      ["00", false, "invalid_input"], ["1\n", false, "invalid_input"], [1, false, "invalid_input"],
    ]) {
      const before = workers;
      const toolAccepts = status !== "invalid_input";
      require((typeof work_limit === "string" && pattern.test(work_limit)) === toolAccepts, "tool allowance schema mismatch");
      require(select({work_limit}) === engineAccepts, "compiled engine allowance mismatch");
      require(JSON.parse(engine.execute(JSON.stringify({...request, work_limit}))).ok === engineAccepts, "engine allowance mismatch");
      const result = await relaxation.execute({...args, work_limit});
      require(result.status === status && workers - before === Number(toolAccepts),
        `tool allowance ${work_limit} returned ${result.status}, expected ${status}`);
      if (toolAccepts) require(result.report.relaxation.work_limit === work_limit, "receipt changed the allowance");
    }
    const before = workers;
    for (const evidence_row of [null, -1, 64]) {
      const {status} = await relaxation.execute({...args, evidence_row});
      require(status === "invalid_input" && workers === before, "invalid ordinal started a Worker");
    }
    const ownUndefined = {work_limit: "0", evidence_row: undefined};
    require(!select(ownUndefined) && select(JSON.parse(JSON.stringify(ownUndefined))),
      "actual JSON serialization must omit a JS-only undefined field");
    const selected = JSON.parse(engine.execute(JSON.stringify({...request, evidence_row: 63})));
    require(selected.ok && selected.report.selected_evidence.artifact.status === "missing_row",
      "in-range ordinal without a row did not retain its reason");
    const comparisons = {source, scenarios: ["S", "T"], property: "P", solver: "exhaustive"};
    const atCap = await aggregate.execute({...comparisons, work_limit: "2500000"});
    const over = await aggregate.execute({...comparisons, work_limit: "2500001"});
    require(atCap.status === "checked" && over.status === "batch_limit" && over.count === 2,
      `aggregate allowance mismatch: ${atCap.status} / ${over.status}`);
  } finally {
    globalThis.Worker = NativeWorker;
  }
}

export async function runFixture(mode) {
  const start = performance.now();
  const engine = await import("./pkg/engine.js");
  await engine.default();
  let select;
  let reportShape;
  if (mode === "bindings") {
    ({isFairnessSelection: select} = await import("/fixture/parse.mjs"));
    ({default: reportShape} = await import("/fixture/report-validate.mjs"));
  }
  const startupMs = performance.now() - start;
  const {requests, reports} = await (await fetch("/fixture/corpus")).json();
  const encoder = new TextEncoder();
  const specimens = reports.map(({text, bytes, shape, rule}) => ({
    value: bytes ? null : JSON.parse(text), bytes: bytes ? new Uint8Array(bytes) : encoder.encode(text), shape, rule,
  }));
  if (select) {
    for (const {text, shape} of requests) require(select(JSON.parse(text)) === shape, "parsed request disagreement");
    for (const specimen of specimens) {
      if (specimen.shape !== null) require(reportShape(specimen.value) === specimen.shape, "parsed report disagreement");
      require((engine.fairness_relaxation_issue(specimen.bytes) ?? null) === specimen.rule, "report rule disagreement");
    }
  }
  const rounds = 32;
  const selectedCases = requests.map(({text, shape}) => ({value: JSON.parse(text), shape}));
  const evaluationStart = performance.now();
  for (let round = 0; round < rounds; round++) {
    require(JSON.parse(engine.execute(JSON.stringify(request))).ok === true, "engine workload failed");
    for (const sample of selectedCases) {
      if (select) require(select(sample.value) === sample.shape, "unstable selection result");
    }
    for (const specimen of specimens) {
      if (reportShape && specimen.shape !== null) require(reportShape(specimen.value) === specimen.shape, "unstable shape result");
      if (select) require((engine.fairness_relaxation_issue(specimen.bytes) ?? null) === specimen.rule, "unstable report rule");
    }
  }
  const evaluationMs = performance.now() - evaluationStart;
  const measured = {startupMs, evaluationMs, specimens: rounds * (selectedCases.length + specimens.length)};
  return measured;
}

export async function verifyPolicy() {
  const engine = await import("./pkg/engine.js");
  const {isFairnessSelection} = await import("/fixture/parse.mjs");
  await checkWorkbenchPolicy(engine, isFairnessSelection);
}

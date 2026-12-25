// Isolated browser diagnostics for the private W18b experiment.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import path from "node:path";

const require = createRequire(new URL("../crates/web/bridge/package.json", import.meta.url));
const { chromium, webkit } = require("@playwright/test");
const revision = execFileSync("git", ["rev-parse", "HEAD"], {
  cwd: new URL("..", import.meta.url),
  encoding: "utf8",
}).trim();
assert.equal(revision, process.env.GITHUB_SHA, "incorrect checkout for study receipt");
assert.equal(process.argv.length, 3, "provide the wasm-bindgen output directory");
const dist = path.resolve(process.argv[2]);
const sha256 = (value) => createHash("sha256").update(value).digest("hex");

const workerName = "safety-orbit-study-worker.mjs";
const assets = new Map([
  ["orbit_engine.js", ["text/javascript", readFileSync(path.join(dist, "orbit_engine.js"))]],
  ["orbit_engine_bg.wasm", ["application/wasm", readFileSync(path.join(dist, "orbit_engine_bg.wasm"))]],
  [workerName, ["text/javascript", readFileSync(new URL(workerName, import.meta.url))]],
]);
const artifacts = Object.fromEntries(
  [...assets].map(([name, [, bytes]]) => [name, sha256(bytes)]),
);
artifacts["check-safety-orbit-study.mjs"] = sha256(readFileSync(new URL(import.meta.url)));

const twoPhaseBase = readFileSync(
  new URL("../examples/two-phase-commit/two_phase_commit.model", import.meta.url), "utf8",
);
assert.equal(twoPhaseBase.split("scope RM = exactly 2").length, 3);
const twoPhase = twoPhaseBase.replaceAll("scope RM = exactly 2", "scope RM = exactly 4");
const fairLock = readFileSync(
  new URL("../examples/fair-lock/fair_lock.model", import.meta.url), "utf8",
);
const cases = [
  { name: "safe-2pc4", source: twoPhase, scenario: "Safe", property: "Consistent", participant: "RM", limit: 50_000_000, outcome: "Holds" },
  { name: "broken-2pc4", source: twoPhase, scenario: "Broken", property: "Consistent", participant: "RM", limit: 50_000_000, outcome: "Violation", depth: 11 },
  { name: "bounded-2pc4", source: twoPhase, scenario: "Safe", property: "Consistent", participant: "RM", limit: 1, outcome: "Cutoff" },
  { name: "fair-lock", source: fairLock, scenario: "Weak", property: "MutualExclusion", participant: "Client", limit: 50_000_000, outcome: "Holds", rejectsNamedScope: true },
];

const server = createServer((request, response) => {
  if (request.url === "/") {
    response.writeHead(200, { "Content-Type": "text/html" }).end("<title>Safety orbit study</title>");
    return;
  }
  const asset = assets.get(request.url.slice(1));
  if (!asset) {
    response.writeHead(404).end();
    return;
  }
  const [kind, bytes] = asset;
  response.writeHead(200, { "Content-Type": kind, "Cache-Control": "no-store" }).end(bytes);
});

async function measure(page, testCase, quotient) {
  const observed = await page.evaluate(async ({ workerName, input }) => {
    const worker = new Worker("/" + workerName, { type: "module" });
    let timer;
    try {
      return await new Promise((resolve, reject) => {
        timer = setTimeout(() => reject(new Error("study worker timed out")), 60_000);
        worker.onmessage = ({ data }) => resolve(data);
        worker.onerror = (error) => reject(new Error(error.message));
        worker.onmessageerror = () => reject(new Error("could not read study worker result"));
        worker.postMessage(input);
      });
    } finally {
      clearTimeout(timer);
      worker.terminate();
    }
  }, { workerName, input: { ...testCase, quotient } });
  const { result, replay, before, after, elapsed } = observed;
  assert.equal(observed.error, undefined);
  assert(Number.isFinite(elapsed) && elapsed >= 0);
  assert(Number.isSafeInteger(before) && before > 0 && before % 65_536 === 0);
  assert(Number.isSafeInteger(after) && after >= before && after % 65_536 === 0);
  if (quotient && testCase.rejectsNamedScope) {
    assert.equal(result.ok, false);
    assert.equal(result.kind, "Unsupported");
  } else {
    assert.equal(result.ok, true, JSON.stringify(result));
    assert.equal(result.scenario, testCase.scenario);
    assert.equal(result.property, testCase.property);
    assert.equal(result.outcome, testCase.outcome);
    if (testCase.outcome !== "Cutoff") {
      assert.equal(result.coverage, quotient ? "representatives" : "labeled");
    }
    for (const counter of ["work", "states", "named_edges"]) {
      assert.match(result[counter], /^(0|[1-9]\d*)$/);
    }
    assert(BigInt(result.work) <= BigInt(testCase.limit));
  }
  const { trace, ...summary } = result;
  if (testCase.depth !== undefined) {
    assert(trace);
    const { payload } = JSON.parse(trace);
    assert.equal(payload.witness.steps.length, testCase.depth);
    assert.equal(replay.ok, true, JSON.stringify(replay));
    assert.equal(replay.report.selection.scenario, testCase.scenario);
    assert.equal(replay.report.selection.property, testCase.property);
    assert.deepEqual(replay.report.witness, payload.witness);
    summary.replay_work = replay.report.work;
    summary.shortest_failure = payload.witness.steps.length;
    summary.trace_sha256 = sha256(trace);
  } else {
    assert.equal(trace ?? null, null);
    assert.equal(replay, null);
  }
  return { ...summary, wasm_before: before, wasm_after: after, elapsed_ms: elapsed };
}

async function browserStudy(engine, url) {
  const browser = await engine.launch();
  try {
    const page = await browser.newPage();
    await page.goto(url);
    for (const [name] of assets) {
      const response = await page.request.get(url + name);
      assert.equal(response.ok(), true);
      assert.equal(sha256(await response.body()), artifacts[name]);
    }
    const workloads = [];
    for (const testCase of cases) {
      const samples = { fresh: [], quotient: [] };
      const repeats = testCase.name.endsWith("2pc4") && testCase.outcome !== "Cutoff" ? 3 : 1;
      for (let i = 0; i < repeats; i++) {
        const order = i % 2 ? [true, false] : [false, true];
        for (const quotient of order) {
          samples[quotient ? "quotient" : "fresh"].push(await measure(page, testCase, quotient));
        }
      }
      if (testCase.name === "safe-2pc4") {
        assert(samples.fresh.every((sample) => sample.states === "1568"));
        assert(samples.quotient.every((sample) => sample.states === "166"));
      }
      for (const lane of [samples.fresh, samples.quotient]) {
        const semantics = ({ elapsed_ms, wasm_before, wasm_after, ...rest }) => rest;
        for (const sample of lane) assert.deepEqual(semantics(sample), semantics(lane[0]));
      }
      workloads.push({
        workload: testCase.name, source_sha256: sha256(testCase.source),
        scenario: testCase.scenario, property: testCase.property, work_limit: testCase.limit, samples,
      });
    }
    return { browser: engine.name(), browser_version: browser.version(), workloads };
  } finally {
    await browser.close();
  }
}

await new Promise((listen, reject) => {
  server.once("error", reject);
  server.listen(0, "127.0.0.1", listen);
});
const url = "http://127.0.0.1:" + server.address().port + "/";
try {
  const browsers = [];
  for (const engine of [chromium, webkit]) {
    browsers.push(await browserStudy(engine, url));
  }
  console.log(JSON.stringify({
    revision, artifacts, browsers,
    node_version: process.version,
    playwright_version: require("@playwright/test/package.json").version,
  }));
} finally {
  await new Promise((resolve) => server.close(resolve));
}

// Compare the production Worker from two builds of the same revision.
import assert from "node:assert/strict";
import { benchmarkBuildIdentity, benchmarkReplyMatchesRequest, benchmarkReplyValidator } from "./benchmark-build-identity.mts";
import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import http from "node:http";
import { createRequire } from "node:module";
import { availableParallelism, arch, platform, release } from "node:os";
import path from "node:path";
import { chromium, webkit } from "@playwright/test";

const sha256 = bytes => createHash("sha256").update(bytes).digest("hex");
const [revision, standard, owned] = process.argv.slice(2);
assert(/^[a-f0-9]{40}$/.test(revision ?? "") && standard && owned && process.argv.length === 5,
  "usage: solver-benchmark.mjs REVISION SOLVER_DISABLED_DIST OWNED_DIST");
// Preserve the historical evidence key "standard" for the solver-disabled control.
const directories = { standard, owned };
const variants = Object.keys(directories);
const memoryCeilingBytes = 512 * 1024 * 1024;
const assets = new Map();
const builds = {};
const replyValidators = new Map();
const worker = await readFile(new URL("./capacity-worker.mjs", import.meta.url));
for (const [variant, directory] of Object.entries(directories)) {
  const identity = benchmarkBuildIdentity(
    JSON.parse(await readFile(path.join(directory, "build.json"), "utf8")), revision);
  const validator = await benchmarkReplyValidator(directory,identity.artifacts_sha256,"check_verified");
  replyValidators.set(variant,validator.validate);
  const files = {[validator.name]:validator.identity};
  assets.set(`/${variant}/`, ["text/html", "<!doctype html><title>Solver benchmark</title>"]);
  assets.set(`/${variant}/capacity-worker.mjs`, ["text/javascript", worker]);
  for (const name of ["engine-worker.js", "engine.js", "engine_bg.wasm"]) {
    const bytes = await readFile(path.join(directory, "pkg", name));
    const digest = sha256(bytes);
    assert.equal(digest, identity.artifacts_sha256[`pkg/${name}`], `${variant} ${name}`);
    files[name] = { bytes: bytes.length, sha256: digest };
    assets.set(`/${variant}/pkg/${name}`, [
      name.endsWith(".wasm") ? "application/wasm" : "text/javascript", bytes,
    ]);
  }
  builds[variant] = files;
}
assert.notEqual(builds.standard["engine_bg.wasm"].sha256, builds.owned["engine_bg.wasm"].sha256);

const publishing = await readFile(new URL("../../../examples/structural-proof/publishing.model", import.meta.url), "utf8");
const cases = [
  { name: "small-auto", solver: "auto", workLimit: "10000",
    source: `model T {
  const b: Bool
  invariant Valid = b or not b
  scenario S {}
  check Valid in S
}` },
  { name: "publishing-auto", solver: "auto", workLimit: "5000000", source: publishing },
  { name: "publishing-zero", solver: "auto", workLimit: "0", source: publishing },
];

async function measure(page, request) {
  return page.evaluate(request => new Promise((resolve, reject) => {
    const began = performance.now();
    const worker = new Worker("./capacity-worker.mjs", { type: "module" });
    const timeout = setTimeout(() => finish(new Error("timed out awaiting solver worker")), 30_000);
    let startupMs;
    let readyBytes;
    let resultBytes;
    let started;
    const samples = [];
    function finish(error) {
      clearTimeout(timeout);
      worker.terminate();
      if (error) reject(error);
      else resolve({ startupMs, readyBytes, samples });
    }
    function send() {
      started = performance.now();
      worker.postMessage(JSON.stringify({ id: String(samples.length), revision: "benchmark", request }));
    }
    worker.onerror = event => finish(new Error(event.message));
    worker.onmessage = event => {
      const now = performance.now();
      const packet = JSON.parse(event.data);
      if (packet.type === "error") {
        finish(new Error(packet.message));
      } else if (packet.type === "memory-sample") {
        if (packet.requestType === "ready") readyBytes = packet.wasmBytes;
        else if (packet.id === String(samples.length)) resultBytes = packet.wasmBytes;
      } else if (packet.type === "ready") {
        startupMs = now - began;
        send();
      } else if (packet.type === "result") {
        if (packet.id !== String(samples.length) || packet.revision !== "benchmark") {
          finish(new Error("unexpected Worker response identity"));
          return;
        }
        samples.push({ elapsedMs: now - started, wasmBytes: resultBytes,
          response: JSON.parse(packet.response) });
        resultBytes = undefined;
        if (samples.length === 2) finish();
        else send();
      }
    };
  }), request);
}

function validate(fixture, variant, sample, sourceSha256) {
  assert(Number.isFinite(sample.startupMs) && sample.startupMs >= 0);
  assert(Number.isSafeInteger(sample.readyBytes) && sample.readyBytes > 0 && sample.readyBytes % 65536 === 0);
  const [cold, warm] = sample.samples;
  const validateReply = replyValidators.get(variant);
  assert(validateReply && validateReply(cold.response) && validateReply(warm.response),
    `Invalid ${variant} verified check reply`);
  assert.deepEqual(warm.response, cold.response);
  return sample.samples.map(({ response, elapsedMs, wasmBytes }, index) => {
    assert(Number.isFinite(elapsedMs) && elapsedMs >= 0);
    assert(Number.isSafeInteger(wasmBytes) && wasmBytes >= sample.readyBytes && wasmBytes % 65536 === 0);
    assert(wasmBytes <= memoryCeilingBytes, `${fixture.name} ${variant} exceeded linear memory limit`);
    const timing = { mode: index === 0 ? "cold-query" : "warm-query", elapsedMs, wasmBytes };
    if (fixture.name === "publishing-auto" && variant === "standard") {
      assert.equal(response.ok, false, JSON.stringify(response));
      assert.equal(response.error.kind, "unsupported");
      assert.equal(response.error.message,
        "cannot enumerate free constant 'grants': its domain has more than 4,294,967,295 values");
      return { ...timing, diagnostic: response.error };
    }
    assert.equal(response.ok, true, JSON.stringify(response));
    assert(benchmarkReplyMatchesRequest("check_verified",response), "Expected an unpinned verified check reply");
    const result = response.report.result;
    const { verdict, solver, evidence, selection } = result;
    assert.equal(result.source_sha256, sourceSha256);
    assert.equal(result.work_limit, fixture.workLimit);
    assert.equal(selection.scenario, "S");
    assert.equal(selection.property, "Valid");
    assert.equal(solver.requested, fixture.solver);
    const work = evidence.work ?? evidence.stats?.work;
    assert.notEqual(work, undefined, "missing check work");
    const selected = variant === "owned" && fixture.name !== "small-auto" ? "owned" : "exhaustive";
    assert.equal(solver.selected, selected);
    assert.equal(solver.reason, variant === "standard" ? "solver_unavailable"
      : selected === "owned" ? "supported_structural_query" : "small_search_space");
    if (fixture.name === "publishing-zero") {
      assert.equal(verdict, "cutoff");
      assert.equal(selected === "owned" ? work.budget.used : work, "0");
    } else if (fixture.name === "publishing-auto") {
      assert.equal(verdict, "holds");
      assert.deepEqual(evidence.basis, { kind: "checked_contradiction", phase: "target" });
      assert(result.instance, "expected verified admissible configuration");
      assert.equal(work.budget.kind, "verified");
      for (const phase of ["target", "facts", "typed_verification", "proof_verification"]) {
        assert.match(work[phase].used, /^[1-9][0-9]*$/);
      }
    } else {
      assert.equal(verdict, "holds");
    }
    return { ...timing, verdict, solver, work };
  });
}

const server = http.createServer((request, response) => {
  const asset = assets.get(request.url);
  if (!asset) return response.writeHead(404).end();
  const [type, content] = asset;
  response.writeHead(200, { "Content-Type": type, "Cache-Control": "no-store" }).end(content);
});
await new Promise((resolve, reject) => server.once("error", reject).listen(0, "127.0.0.1", resolve));
try {
  const trials = 10;
  const browsers = {};
  for (const engine of [chromium, webkit]) {
    const browser = await engine.launch();
    try {
      const page = await browser.newPage();
      const rows = [];
      for (const fixture of cases) {
        const { source, solver, workLimit } = fixture;
        const sourceSha256 = sha256(source);
        const request = JSON.stringify({ source, solver, operation: "check_verified",
          scenario: "S", property: "Valid", options: { work_limit: workLimit } });
        for (let trial = 0; trial < trials; trial++) {
          const order = trial % 2 === 0 ? variants : [...variants].reverse();
          for (const variant of order) {
            await page.goto(`http://127.0.0.1:${server.address().port}/${variant}/`);
            const sample = await measure(page, request);
            const samples = validate(fixture, variant, sample, sourceSha256);
            rows.push({ fixture: fixture.name, sourceSha256, workLimit, variant, trial,
              startupMs: sample.startupMs, readyBytes: sample.readyBytes, samples });
          }
        }
      }
      browsers[engine.name()] = { version: browser.version(), rows };
    } finally {
      await browser.close();
    }
  }
  const require = createRequire(import.meta.url);
  const harness = {
    benchmark: sha256(await readFile(new URL(import.meta.url))),
    build_identity: sha256(await readFile(new URL("./benchmark-build-identity.mts", import.meta.url))),
    instrumentation: sha256(worker),
  };
  console.log(JSON.stringify({ revision, trials, builds, browsers, harness, memoryCeilingBytes,
    runner: { node: process.version, arch: arch(), platform: platform(), release: release(),
      playwright: require("@playwright/test/package.json").version,
      availableThreads: availableParallelism() },
  }, null, 2));
} finally {
  server.close();
}

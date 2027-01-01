// Measure an exact production Worker against the native campaign receipts.
import assert from "node:assert/strict";
import { benchmarkReplyMatchesRequest, benchmarkBuildIdentity, benchmarkReplyValidator } from "./benchmark-build-identity.mts";
import { createHash } from "node:crypto";
import { appendFile, mkdir, readFile, writeFile } from "node:fs/promises";
import http from "node:http";
import { createRequire } from "node:module";
import { arch, platform, release } from "node:os";
import path from "node:path";
import { chromium, webkit } from "@playwright/test";

const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const [revision, distribution, evidence] = process.argv.slice(2);
assert(/^[a-f0-9]{40}$/.test(revision ?? "") && distribution && evidence
  && process.argv.length === 5, "usage: ben-or-benchmark.mjs REVISION WEB_DIST EVIDENCE");
const native = JSON.parse(await readFile(path.join(evidence, "native.json")));
assert.equal(native.revision, revision);
assert(native.trial_count >= 1 && native.trial_count <= 30 && native.cases.length === 7);
const buildBytes = await readFile(path.join(distribution, "build.json"));
const build = benchmarkBuildIdentity(JSON.parse(buildBytes), revision);
const instrumentation = await readFile(new URL("./capacity-worker.mjs", import.meta.url));
const assets = new Map([
  ["/", ["text/html", "<!doctype html><title>Workbench Ben-Or benchmark</title>"]],
  ["/capacity-worker.mjs", ["text/javascript", instrumentation]],
]);
const workerAssets = {};
const packaged = path.join(evidence, "browser-build");
await mkdir(packaged);
await mkdir(path.join(packaged, "pkg"));
await writeFile(path.join(packaged, "build.json"), buildBytes, { flag: "wx" });
for (const name of ["engine-worker.js", "engine.js", "engine_bg.wasm"]) {
  const key = `pkg/${name}`;
  const bytes = await readFile(path.join(distribution, key));
  const digest = hash(bytes);
  assert.equal(digest, build.artifacts_sha256[key], key);
  workerAssets[key] = digest;
  await writeFile(path.join(packaged, key), bytes, { flag: "wx" });
  assets.set(`/${key}`, [name.endsWith(".wasm") ? "application/wasm" : "text/javascript", bytes]);
}

const replyValidators = new Map();
const validatorAssets = {};
for (const operation of ["describe", "check", "replay"]) {
  const validator = await benchmarkReplyValidator(distribution,build.artifacts_sha256,operation);
  replyValidators.set(operation,validator.validate);
  validatorAssets[validator.name] = validator.identity.sha256;
  await writeFile(path.join(packaged,validator.name),validator.bytes,{flag:"wx"});
}

function validateReplyContracts({samples}) {
  for (const {operation,response} of samples) {
    const validate = replyValidators.get(operation);
    assert(validate && validate(response) && benchmarkReplyMatchesRequest(operation,response), `Invalid ${operation} benchmark reply`);
  }
}

async function measure(page, { source, scenario, property, limit, sourceSha256, prepareOnly }) {
  return page.evaluate(({ source, scenario, property, limit, sourceSha256, prepareOnly }) =>
    new Promise((resolve, reject) => {
      const startedAt = performance.now();
      const worker = new Worker("./capacity-worker.mjs", { type: "module" });
      const timeout = setTimeout(() => finish(new Error(`Worker deadline: ${scenario}/${property}`)), 60_000);
      const samples = [];
      let startupMs, requestedAt, readyBytes, wasmBytes, next;

      function finish(error) {
        clearTimeout(timeout);
        worker.terminate();
        if (error) reject(error);
        else resolve({ startupMs, readyBytes, samples });
      }

      function send(operation, trace) {
        const request = { operation, source };
        if (operation === "check") {
          Object.assign(request, { scenario, property, options: { work_limit: limit } });
        } else if (operation === "replay") {
          Object.assign(request, { trace });
        }
        requestedAt = performance.now();
        next = operation;
        worker.postMessage(JSON.stringify({
          id: String(samples.length), revision: sourceSha256, request: JSON.stringify(request),
        }));
      }

      worker.onerror = event => finish(new Error(event.message));
      worker.onmessage = event => {
        try {
          const now = performance.now();
          const packet = JSON.parse(event.data);
          if (packet.type === "error") throw new Error(packet.message);
          if (packet.type === "memory-sample") {
            if (packet.requestType === "ready") readyBytes = packet.wasmBytes;
            else if (packet.id === String(samples.length)) wasmBytes = packet.wasmBytes;
          } else if (packet.type === "ready") {
            startupMs = now - startedAt;
            send(prepareOnly ? "describe" : "check");
          } else if (packet.type === "result") {
            if (packet.id !== String(samples.length) || packet.revision !== sourceSha256) {
              throw new Error("Worker response identity changed");
            }
            const response = JSON.parse(packet.response);
            if (!response.ok) throw new Error(JSON.stringify(response));
            samples.push({ operation: next, elapsedMs: now - requestedAt, wasmBytes, response });
            wasmBytes = undefined;
            if (prepareOnly || next === "replay") finish();
            else if (samples.length === 1) send("check");
            else if (response.report.trace) send("replay", response.report.trace);
            else finish();
          }
        } catch (error) {
          finish(error);
        }
      };
    }), { source, scenario, property, limit, sourceSha256, prepareOnly });
}

function validateMemory({ startupMs, readyBytes, samples }) {
  assert(Number.isFinite(startupMs) && startupMs >= 0);
  assert(Number.isSafeInteger(readyBytes) && readyBytes > 0 && readyBytes % 65536 === 0);
  for (const sample of samples) {
    assert(Number.isFinite(sample.elapsedMs) && sample.elapsedMs >= 0);
    assert(Number.isSafeInteger(sample.wasmBytes) && sample.wasmBytes >= readyBytes);
    assert(sample.wasmBytes <= 768 * 1024 * 1024, "linear memory exceeds measurement budget");
  }
}

function validate(c, run, measured, nativeTrace) {
  validateMemory(measured);
  const [cold, warm, replay] = measured.samples;
  assert.equal(cold.operation, "check");
  assert.equal(warm.operation, "check");
  assert.deepEqual(warm.response, cold.response);
  const { selection, outcome, stats, trace } = cold.response.report;
  assert.equal(selection.scenario, c.scenario);
  assert.equal(selection.property, c.property);
  assert.equal(outcome, c.verdict);
  assert.deepEqual(stats, run.stats);
  if (c.verdict === "violation") {
    const saved = JSON.parse(trace).payload;
    assert.equal(saved.source_sha256, run.source_sha256);
    assert.equal(saved.scenario, c.scenario);
    assert.equal(saved.property, c.property);
    assert.equal(hash(trace), hash(nativeTrace), "Native and browser trace bytes differ");
    assert.equal(replay.operation, "replay");
    assert.deepEqual(replay.response.report.witness, saved.witness);
  } else {
    assert.equal(trace, null);
    assert.equal(replay, undefined);
  }
  return measured;
}

function compact({ startupMs, readyBytes, samples }) {
  return { startupMs, readyBytes,
    samples: samples.map(({ response, ...sample }) => ({
      ...sample, response_sha256: hash(JSON.stringify(response)),
      ...(response.report.stats ? { stats: response.report.stats } : {}),
      ...(response.report.trace ? { trace_sha256: hash(response.report.trace) } : {}),
      outcome: response.report.outcome ?? response.report.kind,
    })),
  };
}

function summaries(rows) {
  const summary = {};
  for (const c of native.cases) {
    const name = `${c.scenario}-${c.property}`;
    const matches = rows.filter(row => row.case === name);
    summary[name] = {};
    const modes = {
      fresh_worker: row => row.startupMs + row.samples[0].elapsedMs,
      first_check: row => row.samples[0].elapsedMs,
      warm: row => row.samples[1].elapsedMs,
      replay: row => row.samples[2]?.elapsedMs,
    };
    for (const [mode, elapsed] of Object.entries(modes)) {
      const times = matches.map(elapsed)
        .filter(value => value !== undefined).sort((a, b) => a - b);
      if (!times.length) continue;
      summary[name][mode] = {
        trials: times.length,
        median_ms: (times[Math.floor((times.length - 1) / 2)] + times[Math.floor(times.length / 2)]) / 2,
        p95_ms: times[Math.ceil(times.length * 0.95) - 1],
      };
    }
  }
  return summary;
}

const progress = path.join(evidence, "browser-progress.jsonl");
await writeFile(progress, "", { flag: "wx" });
const record = row => appendFile(progress, JSON.stringify(row) + "\n");
const server = http.createServer((request, response) => {
  const asset = assets.get(request.url);
  if (!asset) return response.writeHead(404).end();
  const [type, content] = asset;
  return response.writeHead(200, { "Content-Type": type, "Cache-Control": "no-store" }).end(content);
});
await new Promise((resolve, reject) => server.once("error", reject).listen(0, "127.0.0.1", resolve));
try {
  const browsers = {};
  for (const engine of [chromium, webkit]) {
    const browser = await engine.launch();
    try {
      const page = await browser.newPage();
      await page.goto(`http://127.0.0.1:${server.address().port}/`);
      const rows = [];
      for (let i = 0; i < native.trial_count; i++) {
        const order = i % 2 === 0 ? native.cases : [...native.cases].reverse();
        const described = new Set();
        for (const c of order) {
          const name = `${c.scenario}-${c.property}`;
          const run = native.runs.find(row => row.case === name && row.trial === i);
          assert(run, `Missing native comparison ${name}/${i}`);
          const source = await readFile(path.join(evidence, c.file), "utf8");
          const sourceSha256 = hash(source);
          assert.equal(sourceSha256, run.source_sha256);
          const request = { source, scenario: c.scenario, property: c.property,
            limit: String(c.work_limit), sourceSha256 };
          if (!described.has(c.file)) {
            const prepared = await measure(page, { ...request, prepareOnly: true });
            validateReplyContracts(prepared);
            validateMemory(prepared);
            assert.equal(prepared.samples[0].operation, "describe");
            assert.equal(prepared.samples[0].response.report.kind, "description");
            const row = { file: c.file, trial: i, preparation: compact(prepared) };
            await record({ browser: engine.name(), ...row });
            rows.push(row);
            described.add(c.file);
          }
          const nativeTrace = c.verdict === "violation"
            ? await readFile(path.join(evidence, `${String(i).padStart(2, "0")}-${name}`, "witness.json"))
            : null;
          try {
            const measured = await measure(page, request);
            validateReplyContracts(measured);
            const row = { case: name, trial: i, source_sha256: sourceSha256, ...compact(measured) };
            await record({ browser: engine.name(), ...row });
            validate(c, run, measured, nativeTrace);
            rows.push(row);
          } catch (error) {
            await record({ browser: engine.name(), case: name, trial: i, error: String(error) });
            throw error;
          }
        }
      }
      browsers[engine.name()] = { version: browser.version(), rows, summary: summaries(rows) };
    } finally {
      await browser.close();
    }
  }
  const require = createRequire(import.meta.url);
  await writeFile(path.join(evidence, "browser.json"), JSON.stringify({
    revision, browsers, workerAssets, validatorAssets, instrumentation_sha256: hash(instrumentation),
    native_sha256: hash(await readFile(path.join(evidence, "native.json"))),
    runner: { node: process.version, arch: arch(), platform: platform(), release: release(),
      playwright: require("@playwright/test/package.json").version },
  }, null, 2) + "\n", { flag: "wx" });
} finally {
  server.close();
}

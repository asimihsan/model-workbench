// Measure an exact production Worker against the native campaign receipts.
import assert from "node:assert/strict";
import { benchmarkReplyMatchesRequest, benchmarkBuildIdentity, benchmarkReplyValidator } from "../benchmark-build-identity.mts";
import { createHash } from "node:crypto";
import { appendFile, mkdir, readFile, writeFile } from "node:fs/promises";
import http from "node:http";
import { createRequire } from "node:module";
import { arch, platform, release } from "node:os";
import path from "node:path";
import { chromium, webkit } from "@playwright/test";
import type { Page } from "@playwright/test";
import type { CheckRequest } from "@workbench/check-request";
import type { DescribeRequest } from "@workbench/describe-request";
import type { ReplayRequest } from "@workbench/replay-request";
import type { OrdinaryCheckReply } from "@workbench/ordinary-check-reply";
import type { DescribeReply } from "@workbench/describe-reply";
import type { ReplayReply } from "@workbench/replay-reply";

type Operation = "describe" | "check" | "replay";
type BrowserRequest = DescribeRequest | Extract<CheckRequest,{operation:"check"}> | Extract<ReplayRequest,{operation:"replay"}>;
type CheckedReply = Extract<OrdinaryCheckReply | DescribeReply | ReplayReply,{ok:true}>;
type Sample = {operation: Operation; elapsedMs: number; wasmBytes: number | null | undefined; response: unknown};
type Measurement = {startupMs: number | undefined; readyBytes: number | null | undefined; samples: Sample[]};
type CheckedMeasurement = Omit<Measurement,"samples"> & {samples: (Sample & {response: CheckedReply})[]};
type BrowserInput = {source: string; scenario: string; property: string; limit: string; sourceSha256: string; prepareOnly?: boolean};
type Packet =
  | {type: "ready"}
  | {type: "error"; message: string}
  | {type: "memory-sample"; requestType: "ready" | "result"; id?: string; wasmBytes: number | null}
  | {type: "result"; id: string; revision: string; response: string};

interface NativeCase {
  scenario: string;
  property: string;
  verdict: string;
  work_limit: number | string;
  file: string;
}
interface NativeRun {
  case: string;
  trial: number;
  source_sha256: string;
  stats: unknown;
}
interface NativeCampaign {
  revision: string;
  trial_count: number;
  cases: NativeCase[];
  runs: NativeRun[];
}

const hash = (bytes: string | Buffer) => createHash("sha256").update(bytes).digest("hex");
const [revision, distribution, evidence] = process.argv.slice(2);
assert(revision && /^[a-f0-9]{40}$/.test(revision) && distribution && evidence
  && process.argv.length === 5, "usage: ben-or-benchmark.mts REVISION WEB_DIST EVIDENCE");
const native: NativeCampaign = JSON.parse(await readFile(path.join(evidence, "native.json"), "utf8"));
assert.equal(native.revision, revision);
assert(native.trial_count >= 1 && native.trial_count <= 30 && native.cases.length === 7);
const buildBytes = await readFile(path.join(distribution, "build.json"));
const build = benchmarkBuildIdentity(JSON.parse(buildBytes.toString("utf8")), revision);
const instrumentation = await readFile(new URL("../capacity-worker.mjs", import.meta.url));
const assets = new Map<string,[string,string | Buffer]>([
  ["/", ["text/html", "<!doctype html><title>Workbench Ben-Or benchmark</title>"]],
  ["/capacity-worker.mjs", ["text/javascript", instrumentation]],
]);
const workerAssets: Record<string,string> = {};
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

const replyValidators = new Map<Operation,(value: unknown) => boolean>();
const validatorAssets: Record<string,string> = {};
for (const operation of (["describe", "check", "replay"] as const)) {
  const validator = await benchmarkReplyValidator(distribution,build.artifacts_sha256,operation);
  replyValidators.set(operation,validator.validate);
  validatorAssets[validator.name] = validator.identity.sha256;
  await writeFile(path.join(packaged,validator.name),validator.bytes,{flag:"wx"});
}

function validateReplyContracts(measured: Measurement): asserts measured is CheckedMeasurement {
  for (const {operation,response} of measured.samples) {
    const validate = replyValidators.get(operation);
    assert(validate && validate(response) && benchmarkReplyMatchesRequest(operation,response), `Invalid ${operation} benchmark reply`);
  }
}

async function measure(page: Page, { source, scenario, property, limit, sourceSha256, prepareOnly }: BrowserInput) {
  return page.evaluate(({ source, scenario, property, limit, sourceSha256, prepareOnly }) =>
    new Promise<Measurement>((resolve, reject) => {
      const startedAt = performance.now();
      const worker = new Worker("./capacity-worker.mjs", { type: "module" });
      const timeout = setTimeout(() => finish(new Error(`Worker deadline: ${scenario}/${property}`)), 60_000);
      const samples: Sample[] = [];
      let startupMs: number | undefined;
      let requestedAt!: number;
      let readyBytes: number | null | undefined;
      let wasmBytes: number | null | undefined;
      let next!: Operation;

      function finish(error?: unknown) {
        clearTimeout(timeout);
        worker.terminate();
        if (error) reject(error);
        else resolve({ startupMs, readyBytes, samples });
      }

      function send(...[operation,trace]: ["describe"] | ["check"] | ["replay",string]) {
        const request: BrowserRequest = operation === "check"
          ? {operation,source,scenario,property,options:{work_limit:limit}}
          : operation === "replay" ? {operation,source,trace} : {operation,source};
        requestedAt = performance.now();
        next = operation;
        worker.postMessage(JSON.stringify({
          id: String(samples.length), revision: sourceSha256, request: JSON.stringify(request),
        }));
      }

      worker.onerror = event => finish(new Error(event.message));
      worker.onmessage = (event: MessageEvent<string>) => {
        try {
          const now = performance.now();
          const packet: Packet = JSON.parse(event.data);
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
            const response: {ok: boolean; report: {trace?: string | null}} = JSON.parse(packet.response);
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

function validateMemory({ startupMs, readyBytes, samples }: Measurement) {
  assert(typeof startupMs === "number" && Number.isFinite(startupMs) && startupMs >= 0);
  assert(typeof readyBytes === "number" && Number.isSafeInteger(readyBytes) && readyBytes > 0 && readyBytes % 65536 === 0);
  for (const sample of samples) {
    assert(Number.isFinite(sample.elapsedMs) && sample.elapsedMs >= 0);
    assert(typeof sample.wasmBytes === "number" && Number.isSafeInteger(sample.wasmBytes) && sample.wasmBytes >= readyBytes);
    assert(sample.wasmBytes <= 768 * 1024 * 1024, "linear memory exceeds measurement budget");
  }
}

function validate(c: NativeCase, run: NativeRun, measured: CheckedMeasurement, nativeTrace: Buffer | null) {
  validateMemory(measured);
  const [cold, warm, replay] = measured.samples;
  assert(cold && cold.operation === "check" && cold.response.report.kind === "check");
  assert(warm && warm.operation === "check");
  assert.deepEqual(warm.response, cold.response);
  const { selection, outcome, stats, trace } = cold.response.report;
  assert.equal(selection.scenario, c.scenario);
  assert.equal(selection.property, c.property);
  assert.equal(outcome, c.verdict);
  assert.deepEqual(stats, run.stats);
  if (c.verdict === "violation") {
    assert(typeof trace === "string" && nativeTrace);
    const saved = JSON.parse(trace).payload;
    assert.equal(saved.source_sha256, run.source_sha256);
    assert.equal(saved.scenario, c.scenario);
    assert.equal(saved.property, c.property);
    assert.equal(hash(trace), hash(nativeTrace), "Native and browser trace bytes differ");
    assert(replay && replay.operation === "replay" && replay.response.report.kind === "replay");
    assert.deepEqual(replay.response.report.witness, saved.witness);
  } else {
    assert.equal(trace, null);
    assert.equal(replay, undefined);
  }
  return measured;
}

function compact({ startupMs, readyBytes, samples }: CheckedMeasurement) {
  return { startupMs, readyBytes,
    samples: samples.map(({ response, ...sample }) => ({
      ...sample, response_sha256: hash(JSON.stringify(response)),
      ...("stats" in response.report && response.report.stats ? { stats: response.report.stats } : {}),
      ...("trace" in response.report && response.report.trace ? { trace_sha256: hash(response.report.trace) } : {}),
      outcome: ("outcome" in response.report ? response.report.outcome : undefined) ?? response.report.kind,
    })),
  };
}

type CaseRow = ReturnType<typeof compact> & {case: string; trial: number; source_sha256: string};
type PreparationRow = {file: string; trial: number; preparation: ReturnType<typeof compact>};
type BrowserRow = CaseRow | PreparationRow;

function summaries(rows: BrowserRow[]) {
  const summary: Record<string,Record<string,{trials:number; median_ms:number; p95_ms:number}>> = {};
  for (const c of native.cases) {
    const name = `${c.scenario}-${c.property}`;
    const matches = rows.filter((row): row is CaseRow => "case" in row && row.case === name);
    const result: typeof summary[string] = {};
    summary[name] = result;
    const modes: Record<string,(row: CaseRow) => number | undefined> = {
      fresh_worker: row => {
        const first = row.samples[0];
        assert(row.startupMs !== undefined && first);
        return row.startupMs + first.elapsedMs;
      },
      first_check: row => row.samples[0]?.elapsedMs,
      warm: row => row.samples[1]?.elapsedMs,
      replay: row => row.samples[2]?.elapsedMs,
    };
    for (const [mode, elapsed] of Object.entries(modes)) {
      const times = matches.map(elapsed)
        .filter(value => value !== undefined).sort((a, b) => a - b);
      if (!times.length) continue;
      const low = times[Math.floor((times.length - 1) / 2)];
      const high = times[Math.floor(times.length / 2)];
      const p95 = times[Math.ceil(times.length * 0.95) - 1];
      assert(low !== undefined && high !== undefined && p95 !== undefined);
      result[mode] = {trials:times.length,median_ms:(low+high)/2,p95_ms:p95};
    }
  }
  return summary;
}

const progress = path.join(evidence, "browser-progress.jsonl");
await writeFile(progress, "", { flag: "wx" });
const record = (row: object) => appendFile(progress, JSON.stringify(row) + "\n");
const server = http.createServer((request, response) => {
  const asset = assets.get(request.url ?? "");
  if (!asset) {
    response.writeHead(404).end();
    return;
  }
  const [type, content] = asset;
  return response.writeHead(200, { "Content-Type": type, "Cache-Control": "no-store" }).end(content);
});
await new Promise<void>((resolve, reject) => server.once("error", reject).listen(0, "127.0.0.1", resolve));
try {
  const address = server.address();
  assert(address && typeof address !== "string", "Missing benchmark server address");
  const browsers: Record<string,{version:string; rows:BrowserRow[]; summary:ReturnType<typeof summaries>}> = {};
  for (const engine of [chromium, webkit]) {
    const browser = await engine.launch();
    try {
      const page = await browser.newPage();
      await page.goto(`http://127.0.0.1:${address.port}/`);
      const rows: BrowserRow[] = [];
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
            const first = prepared.samples[0];
            assert(first && first.operation === "describe" && first.response.report.kind === "description");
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
    harness: {
      benchmark: hash(await readFile(new URL(import.meta.url))),
      build_identity: hash(await readFile(new URL("../benchmark-build-identity.mts",import.meta.url))),
      instrumentation: hash(instrumentation),
    },
    native_sha256: hash(await readFile(path.join(evidence, "native.json"))),
    runner: { node: process.version, arch: arch(), platform: platform(), release: release(),
      playwright: require("@playwright/test/package.json").version },
  }, null, 2) + "\n", { flag: "wx" });
} finally {
  server.close();
}

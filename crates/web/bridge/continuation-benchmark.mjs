// Opt-in timing for the exact published build with the real browser Worker.
import assert from "node:assert/strict";
import { benchmarkBuildIdentity, benchmarkReplyMatchesRequest, benchmarkReplyValidator } from "./benchmark-build-identity.mts";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import { performance } from "node:perf_hooks";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { isDeepStrictEqual as same } from "node:util";
import { installObservation } from "./continuation-observation.mjs";

const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const fixtures = [
  { id: "order-delivery", file: "delivery-policy/order_delivery.model",
    scenario: "ScheduledRetry", property: "DeliveredAfterAcceptance" },
  { id: "fair-lock", file: "fair-lock/fair_lock.model",
    scenario: "Weak", property: "NoStarvation" },
];

export function selectPoint(fixture, report) {
  if (fixture.id === "order-delivery") {
    const through = report.lasso.trigger;
    assert.equal(report.witness.steps[through - 1].action, "accept");
    return through;
  }
  const { initial, steps } = report.witness;
  const result = steps.findIndex((step, index) => {
    if (index < Math.max(report.lasso.loop_start, report.lasso.trigger) || step.action !== "acquire") {
      return false;
    }
    const state = index === 0 ? initial : steps[index - 1].destination;
    const phase = state.find(binding => binding.name === "phase").value;
    return phase.value.length === 2 && phase.value.every(([, value]) => value.value.name === "Waiting");
  });
  assert(result >= 0, "no competing lock grant in the starvation loop");
  return result;
}

export function choose(fixture, report, choices, through) {
  let isRepair;
  let isFailure;
  if (fixture.id === "order-delivery") {
    const order = report.lasso.grounding[0].value;
    const status = (step, name) => step.action === "attempt" && step.destination
      .some(binding => binding.name === "status" && binding.value.value
        .some(([key, value]) => same(key, order) && value.value.name === name));
    isRepair = step => status(step, "RetryQueued");
    isFailure = step => status(step, "Forgotten");
  } else {
    isRepair = step => step.action === "acquire" && same(step.arguments, report.lasso.grounding);
    isFailure = step => same(step, report.witness.steps[through]);
  }
  const repair = choices.findIndex(isRepair);
  const failure = choices.findIndex(isFailure);
  assert(repair >= 0 && failure >= 0 && repair !== failure, "missing distinct branches");
  return { repair, failure };
}

async function stepTo(page, through) {
  const index = page.locator("#step-index");
  await index.fill(String(through));
  await index.press("Tab");
  await page.locator("#continuation-heading").filter({ hasText: new RegExp(`state ${through}$`) })
    .waitFor({ state: "visible" });
}

async function observe(page, selector, operation, replyValidators) {
  const result = await page.evaluate(({ selector, operation }) =>
    window.continuationBenchmark.observe(selector, operation), { selector, operation });
  if (!result.response.ok || !Number.isFinite(result.elapsedMs)) {
    const report = result.response.report;
    throw Object.assign(new Error(`Incomplete ${operation}`), {
      investigation: { operation, limit: result.request.work_limit, work: report?.work,
        outcome: report?.outcome ?? report?.completeness ?? "error",
        error: result.response.error },
    });
  }
  const validator = replyValidators[operation === "replay" ? "replay" : "continuation"];
  assert(validator.validate(result.response) && benchmarkReplyMatchesRequest(operation,result.response,result.request),
    `Invalid ${operation} benchmark reply`);
  return result;
}

function detail({ elapsedMs, replyMs, request, response }) {
  return { elapsedMs, replyMs, limit: request.work_limit, work: response.report.work,
    outcome: response.report.outcome ?? response.report.completeness };
}

async function restartWorker(page, selector, command) {
  await page.evaluate(command => window.continuationBenchmark.pauseNext(command), command);
  await page.locator(selector).click();
  await page.waitForFunction(() => Number.isInteger(window.continuationBenchmark.pausedWorker()));
  const previousWorker = await page.evaluate(() => window.continuationBenchmark.pausedWorker());
  await page.locator("#cancel").click();
  await page.locator("#transport-status").filter({ hasText: "Cancelled" }).waitFor({ state: "visible" });
  assert.equal(await page.locator("#verdict").getAttribute("data-outcome"), "violation");
  return previousWorker;
}

async function sample(page, fixture, original, through, cold, replyValidators) {
  const listButton = "#continuation-list";
  const previousListWorker = cold ? await restartWorker(page, listButton, "choices") : null;
  const list = await observe(page, listButton, "choices", replyValidators);
  if (cold) assert(list.worker > previousListWorker);
  const sourceTrace = hash(original.trace);
  const { choices, completeness, trace_sha256 } = list.response.report;
  assert.equal(completeness, "complete");
  assert.equal(trace_sha256, sourceTrace);
  assert.equal(list.response.report.through, through);
  const indices = choose(fixture, original, choices, through);
  const branches = {};
  for (const [branch, index] of Object.entries(indices)) {
    const button = `.continuation-choices li:nth-child(${index + 1}) button`;
    const previousWorker = cold ? await restartWorker(page, button, "check") : null;
    const measured = await observe(page, button, "branch", replyValidators);
    const { request, response } = measured;
    const expected = branch === "failure" ? "fair_failure"
      : fixture.id === "order-delivery" ? "no_fair_failure" : "discharged";
    assert.equal(response.report.outcome, expected);
    assert.equal(response.report.trace_sha256, sourceTrace);
    assert.equal(response.report.through, through);
    assert.deepEqual(request.command.selected, choices[index]);
    assert.deepEqual(response.report.selected, choices[index]);
    if (cold) assert(measured.worker > previousWorker);
    else assert.equal(measured.worker, list.worker);
    branches[branch] = measured;
  }
  const replay = await observe(page, "#continuation-replay-failure", "replay", replyValidators);
  assert.equal(replay.worker, branches.failure.worker);
  assert.equal(replay.request.trace, branches.failure.response.report.failure_trace);
  const { selection, instance, witness, lasso } = replay.response.report;
  assert.deepEqual(selection, original.selection);
  assert.deepEqual(instance, original.instance);
  assert.deepEqual(witness.initial, original.witness.initial);
  assert.deepEqual(witness.steps.slice(0, through), original.witness.steps.slice(0, through));
  assert.deepEqual(witness.steps[through], choices[indices.failure]);
  assert.equal(lasso.trigger, original.lasso.trigger);
  assert.deepEqual(lasso.grounding, original.lasso.grounding);
  assert.equal(await page.locator("#verdict").getAttribute("data-outcome"), "violation");
  return { list: detail(list), repair: detail(branches.repair), failure: detail(branches.failure),
    replayWork: replay.response.report.work, lastWorker: replay.worker, listWorker: list.worker };
}

function browserRss() {
  const snapshot = spawnSync("ps", ["-e", "-o", "pid=,ppid=,rss="], { encoding: "utf8" });
  if (snapshot.error) throw snapshot.error;
  assert.equal(snapshot.status, 0, snapshot.stderr);
  const entries = snapshot.stdout.trim().split("\n").map(line => line.trim().split(/\s+/).map(Number));
  const descendants = new Set([process.pid]);
  for (let prior = 0; prior < descendants.size;) {
    prior = descendants.size;
    for (const [pid, parent] of entries) if (descendants.has(parent)) descendants.add(pid);
  }
  return entries.filter(([pid]) => pid !== process.pid && pid !== snapshot.pid && descendants.has(pid))
    .reduce((total, [, , rss]) => total + rss, 0);
}

async function buildIdentity(page, base, revision, replyValidators) {
  const response = await page.request.get(new URL("build.json", base).href);
  assert(response.ok(), "missing build identity");
  const build = benchmarkBuildIdentity(await response.json(), revision);
  assert.equal(build.ui, "model-workbench-web");
  for (const name of ["index.html", "pkg/engine-worker.js", "pkg/engine.js", "pkg/engine_bg.wasm"]) {
    assert.match(build.artifacts_sha256[name], /^[a-f0-9]{64}$/);
  }
  for (const [name, digest] of Object.entries(build.artifacts_sha256)) {
    assert(/^[a-zA-Z0-9_./-]+$/.test(name) && !name.split("/").includes("..") && !name.startsWith("/"));
    const asset = await page.request.get(new URL(name, base).href);
    assert(asset.ok(), `missing asset ${name}`);
    const bytes = await asset.body();
    assert.equal(hash(bytes), digest, name);
  }
  const entry = await page.request.get(base);
  assert(entry.ok(), "missing browser entry point");
  assert.equal(hash(await entry.body()), build.artifacts_sha256["index.html"]);
  for (const {name,identity} of Object.values(replyValidators)) {
    assert.equal(build.artifacts_sha256[name], identity.sha256, `served validator differs from trusted ${name}`);
  }
  return build;
}

export function summarize(rows, measure) {
  const times = rows.map(row => measure(row)).sort((a, b) => a - b);
  assert(times.length > 0);
  return { trials: times.length,
    medianMs: (times[Math.floor((times.length - 1) / 2)] + times[Math.floor(times.length / 2)]) / 2,
    p95Ms: times[Math.ceil(times.length * 0.95) - 1] };
}

async function trial(page, base, fixture, sourceDigest, index, emit, replyValidators) {
  await page.addInitScript(installObservation);
  const began = performance.now();
  const url = new URL(base);
  url.searchParams.set("example", fixture.id);
  await page.goto(url.href);
  await page.waitForFunction(({ id, scenario, property }) =>
    document.querySelector("#example")?.value === id &&
    document.querySelector("#scenario")?.value === scenario &&
    document.querySelector("#property")?.value === property &&
    Boolean(document.querySelector("#run:enabled")), fixture);
  const loadMs = performance.now() - began;
  // Continuation starts from the full ordinary report, selected before timing.
  const advanced = page.locator(".advanced summary");
  await advanced.click();
  await page.locator("#solver").selectOption("standard");
  await advanced.click();
  await page.locator("#run").click();
  await page.locator('#verdict[data-outcome="violation"]').waitFor({ state: "visible" });
  const check = await page.evaluate(() => window.continuationBenchmark.lastCheck());
  assert.equal(check?.request.operation,"check");
  assert.equal(hash(check.request.source), sourceDigest);
  assert(Number.isSafeInteger(check.worker) && check.worker > 0, "initial check has no Worker identity");
  assert(replyValidators.check.validate(check.response) && benchmarkReplyMatchesRequest("check",check.response),
    "Invalid ordinary benchmark reply");
  const original = check.response.report;
  assert.equal(original.outcome, "violation");
  assert.equal(original.selection.scenario, fixture.scenario);
  assert.equal(original.selection.property, fixture.property);
  const through = selectPoint(fixture, original);
  await stepTo(page, through);
  const evidence = {
    index, through, trigger: original.lasso.trigger, grounding: original.lasso.grounding,
    globalOutcome: original.outcome, states: original.stats.states,
    namedEdges: original.stats.named_edges, globalWork: original.stats.work,
  };
  const first = await sample(page, fixture, original, through, true, replyValidators);
  emit({ ...evidence, ...first, loadMs, mode: "fresh", browserDescendantsRssKiB: browserRss() });
  await stepTo(page, through - 1);
  await stepTo(page, through);
  const repeat = await sample(page, fixture, original, through, false, replyValidators);
  assert.equal(repeat.listWorker, first.lastWorker, "the repeated branch must use the same Worker");
  emit({ ...evidence, ...repeat, mode: "warm", browserDescendantsRssKiB: browserRss() });
}

async function main(base, revision, output, trustedDist) {
  assert(base?.endsWith("/") && /^[a-f0-9]{40}$/.test(revision ?? "") && output && trustedDist,
    "Usage: node crates/web/bridge/continuation-benchmark.mjs BASE_URL/ REVISION OUTPUT.json TRUSTED_DIST");
  const local = benchmarkBuildIdentity(JSON.parse(await readFile(path.join(trustedDist,"build.json"),"utf8")),revision);
  const replyValidators = {};
  for (const operation of ["check", "continuation", "replay"]) {
    replyValidators[operation] = await benchmarkReplyValidator(trustedDist,local.artifacts_sha256,operation);
  }
  const { chromium, webkit } = await import("@playwright/test");
  const trials = 30;
  const results = [];
  let build;
  for (const engine of [chromium, webkit]) {
    const browser = await engine.launch();
    try {
      const identity = await browser.newPage();
      try {
        const observed = await buildIdentity(identity, base, revision, replyValidators);
        if (build) assert.deepEqual(observed, build);
        else build = observed;
      } finally {
        await identity.close();
      }
      for (const fixture of fixtures) {
        const source = await readFile(new URL(`../../../examples/${fixture.file}`, import.meta.url));
        const sourceSha256 = hash(source);
        const rows = [];
        const failures = [];
        for (let index = 0; index < trials; index++) {
          const page = await browser.newPage();
          page.setDefaultTimeout(15_000);
          try {
            await trial(page, base, fixture, sourceSha256, index, row => rows.push(row), replyValidators);
          } catch (error) {
            failures.push({ index, mode: rows.at(-1)?.index === index ? "warm" : "fresh",
              message: error.message, investigation: error.investigation });
          } finally {
            await page.close();
          }
        }
        const summary = {};
        for (const mode of ["fresh", "warm"]) {
          const samples = rows.filter(row => row.mode === mode);
          if (!samples.length) continue;
          summary[mode] = Object.fromEntries(["list", "repair", "failure"].map(operation =>
            [operation, summarize(samples, row => row[operation].elapsedMs)]));
          if (mode === "fresh") summary[mode].load = summarize(samples, row => row.loadMs);
        }
        results.push({ browser: engine.name(), browserVersion: browser.version(), fixture,
          sourceSha256, sourceBytes: source.length, rows, failures, summary });
      }
    } finally {
      await browser.close();
    }
  }
  const harnessSha256 = {};
  for (const file of ["continuation-benchmark.mjs", "continuation-observation.mjs", "benchmark-build-identity.mts"]) {
    harnessSha256[file] = hash(await readFile(new URL(file, import.meta.url)));
  }
  await writeFile(output, JSON.stringify({
    schema: "model-workbench/continuation-browser-measurement/v1", build, trials, results,
    nodeVersion: process.version, harnessSha256,
    timingScope: "DOM click dispatch to a matched Worker result rendered into the DOM",
    initialWorkerScope: "first request to a replacement Worker after untimed cancellation",
    memoryScope: "sum of Node descendant RSS after each investigation, including replay",
  }, null, 2) + "\n", { flag: "wx" });
  if (results.some(result => result.failures.length)) process.exitCode = 1;
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) {
  await main(...process.argv.slice(2));
}

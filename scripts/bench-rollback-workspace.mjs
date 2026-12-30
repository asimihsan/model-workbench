// Measure a published baseline and a candidate without conflating a docs overlay with a release.
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import fs from "node:fs/promises";
import {createRequire} from "node:module";
import os from "node:os";
import path from "node:path";
import {guidedJourney, observeWorker, workspaceJourney} from "./rollback-benchmark-page.mjs";
import {serveSite} from "./site-server.mjs";

const require = createRequire(new URL("../crates/web/bridge/package.json", import.meta.url));
const {chromium, webkit} = require("@playwright/test");
const [basePath, baseRevision, candidatePath, candidateRevision, output, overlayReceipt] = process.argv.slice(2);
if (output !== "-") {
  await fs.lstat(output).then(() => {
    throw new Error("Choose a new benchmark results file.");
  }, error => {
    if (error.code !== "ENOENT") throw error;
  });
}
const trialCount = Number(process.env.ROLLBACK_WORKSPACE_TRIALS ?? "30");
assert(/^\d+$/.test(process.env.ROLLBACK_WORKSPACE_TRIALS ?? "30"));
assert(Number.isSafeInteger(trialCount) && trialCount >= 1 && trialCount <= 60);
const sha256 = bytes => createHash("sha256").update(bytes).digest("hex");
const digestAt = async file => sha256(await fs.readFile(file));
const engineFiles = ["pkg/engine-worker.js", "pkg/engine.js", "pkg/engine_bg.wasm"];

async function inventory(directory, revision) {
  assert.match(revision, /^[a-f0-9]{40}$/);
  const root = path.resolve(directory);
  const bytes = await fs.readFile(path.join(root, "build.json"));
  const manifest = JSON.parse(bytes);
  assert.equal(manifest.revision, revision);
  const files = {};
  for (const name of (await fs.readdir(root, {recursive:true})).sort()) {
    const file = path.join(root, name);
    const stat = await fs.lstat(file);
    if (stat.isDirectory()) continue;
    assert(stat.isFile(), "Unexpected file type: " + name);
    if (name !== "build.json") files[name.split(path.sep).join("/")] = await digestAt(file);
  }
  const engine = JSON.parse(await fs.readFile(path.join(root, "workbench/build.json")));
  assert.equal(engine.schema_version, 1);
  assert.equal(engine.engine, "model-workbench-wasm");
  assert.equal(engine.revision, revision);
  assert.equal(engine.working_copy_dirty, false);
  const assets = {};
  for (const name of engineFiles) {
    const digest = files["workbench/" + name];
    assert.match(digest, /^[a-f0-9]{64}$/);
    assert.equal(engine.artifacts_sha256[name], digest);
    assets[name] = digest;
  }
  const source = await fs.readFile(path.join(root, "examples/rollback/rollback.model"), "utf8");
  return {root, revision, manifest, manifestSha256:sha256(bytes), files, assets, source};
}

const base = await inventory(basePath, baseRevision);
assert.deepEqual(base.manifest.files, base.files, "Baseline archive contents changed.");
assert.match(candidateRevision, /^[a-f0-9]{40}$/);
const candidate = await inventory(candidatePath, overlayReceipt ? baseRevision : candidateRevision);
let overlay;
if (overlayReceipt) {
  const bytes = await fs.readFile(overlayReceipt);
  overlay = JSON.parse(bytes);
  assert.equal(overlay.candidate, candidateRevision);
  assert.equal(overlay.retained_engine_revision, base.revision);
  assert.equal(candidate.manifestSha256, base.manifestSha256);
  const outsideDocs = files => Object.fromEntries(Object.entries(files).filter(([name]) => !name.startsWith("docs/")));
  assert.deepEqual(outsideDocs(candidate.files), outsideDocs(base.files), "The overlay changed files outside docs.");
  const modules = ["rollback.js", "rollback-workspace.js", "rollback-declarations.js"];
  for (const optional of ["rollback-coverage.js", "article.js", "lesson-results.js"]) {
    if (candidate.files["docs/_static/" + optional]) modules.push(optional);
  }
  for (const name of modules) {
    assert.equal(candidate.files["docs/_static/" + name], overlay.rebuilt_modules[name]);
    assert.match(overlay.rebuilt_modules[name], /^[a-f0-9]{64}$/);
  }
  assert.match(overlay.rebuilt_rollback_html, /^[a-f0-9]{64}$/);
  assert.equal(candidate.files["docs/models/rollback/index.html"], overlay.rebuilt_rollback_html);
  overlay = {receiptSha256:sha256(bytes), files:candidate.files};
} else {
  assert.deepEqual(candidate.manifest.files, candidate.files, "Candidate archive contents changed.");
}
assert.equal(candidate.source, base.source, "The two guides do not check the same source.");

const environment = {
  mode:overlay ? "published_engine_with_docs_overlay" : "packaged_sites",
  baseline:{revision:baseRevision, manifest:base.manifestSha256, assets:base.assets},
  candidate:{revision:candidateRevision, engineRevision:candidate.revision,
    manifest:candidate.manifestSha256, assets:candidate.assets, overlay},
  sameWorkerBytes:engineFiles.every(name => base.assets[name] === candidate.assets[name]),
  modelSha256:sha256(base.source),
  harness:await digestAt(new URL(import.meta.url)),
  pageHarness:await digestAt(new URL("./rollback-benchmark-page.mjs", import.meta.url)),
  server:await digestAt(new URL("./site-server.mjs", import.meta.url)),
  cpu:os.cpus()[0].model, cores:os.availableParallelism(), os:os.release(), node:process.version,
  playwright:require("@playwright/test/package.json").version,
  trialsPerArm:trialCount, viewport:{width:1440,height:1000},
};
const probe = await fs.readFile(new URL("../crates/web/bridge/capacity-worker.mjs", import.meta.url));
environment.memoryProbe = sha256(probe);
const baselineServer = await serveSite(base.root);
let candidateServer;
const guidedWork = ["1444", "682", "2466", "1238"];
const results = [];
try {
  candidateServer = await serveSite(candidate.root);
  const arms = [
    {name:"baseline_guide", origin:baselineServer.origin, run:guidedJourney, work:guidedWork},
    {name:"candidate_guide", origin:candidateServer.origin, run:guidedJourney, work:guidedWork},
    {name:"candidate_workspace", origin:candidateServer.origin, run:workspaceJourney, work:[null, ...guidedWork]},
  ];
  for (const engine of [chromium, webkit]) {
    const browser = await engine.launch();
    try {
      const trials = [];
      const memory = {};
      let commonExecution;
      for (let i = 0; i <= trialCount; i++) {
        const probeMemory = i === trialCount;
        for (let j = 0; j < arms.length; j++) {
          const arm = arms[(i + j) % arms.length];
          const page = await browser.newPage({viewport:environment.viewport});
          try {
            if (probeMemory) {
              await page.route("**/workbench/capacity-worker.mjs", route =>
                route.fulfill({body:probe, contentType:"text/javascript"}));
            }
            await page.addInitScript(observeWorker, probeMemory);
            await page.goto(arm.origin + "/docs/models/rollback/");
            await page.locator("#rollback-lesson").waitFor({state:"visible"});
            const {rows, samples, execution, journeyFrameMs} = await page.evaluate(arm.run, base.source);
            const evidence = {traceSha256:sha256(execution.trace), witnessSha256:sha256(execution.witness)};
            commonExecution ??= evidence;
            assert.deepEqual(evidence, commonExecution, "A study arm checked a different execution.");
            assert.deepEqual(rows.map(row => row.work), arm.work);
            assert(journeyFrameMs >= rows.at(-1).frame);
            rows.forEach((row, index) => {
              const kinds = row.events.map(event => event.type);
              assert.deepEqual(kinds.filter(kind => kind !== "ready"), ["started", "result"]);
              assert.equal(kinds.filter(kind => kind === "ready").length, Number(index === 0));
              assert.equal(kinds.at(-1), "result");
              let previous = 0;
              for (const event of row.events) {
                assert(event.ms >= previous && event.ms <= row.dom);
                if (event.type !== "ready") assert.equal(event.id, String(index + 1));
                previous = event.ms;
              }
              assert(row.frame >= row.dom);
            });
            if (probeMemory) {
              assert.deepEqual(samples.map(([kind]) => kind), ["ready", ...rows.map(() => "result")]);
              assert(samples.every(([,bytes]) => Number.isSafeInteger(bytes) && bytes > 0));
              memory[arm.name] = samples.map(([,bytes]) => bytes);
            } else {
              assert.deepEqual(samples, []);
              trials.push({round:i, arm:arm.name, journeyFrameMs, rows});
            }
          } finally {
            await page.close();
          }
        }
      }
      results.push({browser:engine.name(), version:browser.version(), commonExecution, trials, wasmLinearBytes:memory});
    } finally {
      await browser.close();
    }
  }
} finally {
  baselineServer.server.close();
  candidateServer?.server.close();
}
const receipt = JSON.stringify({environment, results}, null, 2) + "\n";
if (output === "-") process.stdout.write(receipt);
else await fs.writeFile(output, receipt, {flag:"wx"});

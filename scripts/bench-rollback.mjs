import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import fs from "node:fs/promises";
import {createRequire} from "node:module";
import os from "node:os";
import path from "node:path";
import {serveSite} from "./site-server.mjs";

const require = createRequire(new URL("../crates/web/bridge/package.json", import.meta.url));
const {chromium, webkit} = require("@playwright/test");
const [site, revision, destination] = process.argv.slice(2);
assert.match(revision, /^[a-f0-9]{40}$/);
const root = path.resolve(site);
const read = file => fs.readFile(path.join(root, file));
const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const manifest = await read("build.json");
const files = {};
for (const file of await fs.readdir(root, {recursive:true})) {
  const entry = await fs.lstat(path.join(root, file));
  if (entry.isDirectory()) continue;
  assert(entry.isFile(), file);
  if (file !== "build.json") files[file.split(path.sep).join("/")] = hash(await read(file));
}
assert.deepEqual(JSON.parse(manifest), {revision, files}, "Unexpected site revision or contents");
const build = JSON.parse(await read("workbench/build.json"));
assert.equal(build.schema_version, 1);
assert.equal(build.engine, "model-workbench-wasm");
assert.equal(build.revision, revision);
assert.equal(build.working_copy_dirty, false);
for (const name of ["pkg/engine-worker.js", "pkg/engine.js", "pkg/engine_bg.wasm"]) {
  assert(files["workbench/"+name]);
  assert.equal(build.artifacts_sha256[name], files["workbench/"+name]);
}
const model = (await read("examples/rollback/rollback.model")).toString();
const viewport = {width:1440, height:1000};
const capacity = new URL("../crates/web/bridge/capacity-worker.mjs", import.meta.url);
const capacitySource = await fs.readFile(capacity);
const metadata = {
  revision, manifest:hash(manifest), model:hash(model), viewport,
  harness:hash(await fs.readFile(new URL(import.meta.url))),
  server:hash(await fs.readFile(new URL("./site-server.mjs", import.meta.url))),
  probe:hash(capacitySource),
  wasm:files["workbench/pkg/engine_bg.wasm"], cpu:os.cpus()[0].model,
  cores:os.availableParallelism(), os:os.release(), node:process.version,
  playwright:require("@playwright/test/package.json").version,
};

// Run inside the page. Keep the memory probe out of the timed journeys.
function observe(probe) {
  window.samples = [];
  window.events = [];
  const Native = window.Worker;
  window.Worker = class extends Native {
    constructor(url, options) {
      super(probe ? new URL("../capacity-worker.mjs", url) : url, options);
      // The probe dynamically imports the real worker. Its message handler
      // is installed only after import, so hold the first request until ready.
      const send = this.postMessage.bind(this);
      const queued = [];
      if (probe) this.postMessage = data => queued.push(data);
      this.addEventListener("message", event => {
        const now = performance.now();
        const message = JSON.parse(event.data);
        if (message.type === "memory-sample") {
          event.stopImmediatePropagation();
          window.samples.push([message.requestType, message.wasmBytes]);
        } else {
          window.events.push({now, type:message.type, id:message.id});
          if (probe && message.type === "ready") {
            this.postMessage = send;
            for (const data of queued) send(data);
          }
        }
      });
    }
  };
}

async function journey(source) {
  const get = id => document.getElementById("lesson-" + id);
  if (get("source").value !== source) throw Error("Wrong exercise source");
  const rows = [];
  let witness, trace;
  const expected = ["violation", "Replay verified", "blocked at call 3", "holds · 6 states"];
  for (const [index, text] of expected.entries()) {
    window.events = [];
    const start = performance.now();
    get("run").click();
    const output = get("result");
    await new Promise((resolve, reject) => {
      const observer = new MutationObserver(() => {
        if (output.textContent === "Checking…") return;
        observer.disconnect();
        clearTimeout(timer);
        resolve();
      });
      const timer = setTimeout(() => {observer.disconnect(); reject(Error("No result at step " + index + " " + JSON.stringify(window.events)));}, 15000);
      observer.observe(output, {childList:true});
    });
    const dom = performance.now() - start;
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const frame = performance.now() - start;
    if (!output.textContent.includes(text)) throw Error(output.textContent);
    const r = JSON.parse(get("evidence").textContent).report;
    if (index === 0) {
      if (!r.witness || !r.trace || r.outcome !== "violation") throw Error("Missing failure");
      witness = JSON.stringify(r.witness);
      trace = r.trace;
    }
    if (index === 1 && JSON.stringify(r.witness) !== witness) throw Error("Replay differs");
    if (index === 2 && (r.baseline.replay.trace !== trace || r.status !== "complete")) {
      throw Error("Different baseline or incomplete contrast");
    }
    if (index === 3 && r.outcome !== "holds") throw Error("Missing FIFO verification");
    const events = window.events.map(({type, now, id}) => ({type, ms:now-start, id}));
    rows.push({events, dom, frame, work:r.work ?? r.stats.work});
  }
  return {rows, samples:window.samples};
}

const {server, origin} = await serveSite(root);
const results = [];
try {
  for (const engine of [chromium, webkit]) {
    const browser = await engine.launch();
    try {
      const trials = [];
      let memory;
      for (let i = 0; i <= 30; i++) {
        const probe = i === 30;
        console.error(engine.name(), probe ? "memory probe" : "trial " + (i + 1));
        const page = await browser.newPage({viewport});
        if (probe) {
          await page.route("**/workbench/capacity-worker.mjs", route =>
            route.fulfill({body:capacitySource, contentType:"text/javascript"}));
        }
        await page.addInitScript(observe, probe);
        await page.goto(origin + "/docs/models/rollback/");
        const {rows, samples} = await page.evaluate(journey, model);
        assert.deepEqual(rows.map(row => row.work), ["1444", "682", "2466", "1238"]);
        for (const [step, row] of rows.entries()) {
          const kinds = row.events.map(event => event.type);
          assert.deepEqual(kinds.filter(kind => kind !== "ready"), ["started", "result"]);
          assert.equal(kinds.filter(kind => kind === "ready").length, Number(step === 0));
          let previous = 0;
          for (const event of row.events) {
            assert(event.ms >= previous && event.ms <= row.dom);
            if (event.type !== "ready") assert.equal(event.id, String(step + 1));
            previous = event.ms;
          }
          assert(row.frame >= row.dom);
        }
        if (probe) {
          assert.deepEqual(samples.map(([kind]) => kind), ["ready", ...Array(4).fill("result")]);
          memory = samples.map(([,bytes]) => bytes);
          assert(memory.every(bytes => Number.isSafeInteger(bytes) && bytes > 0));
        } else {
          assert.deepEqual(samples, []);
          trials.push({trial:i, rows});
        }
        await page.close();
      }
      // A cutoff is deliberately outside the measured successful paths.
      const control = await browser.newPage({viewport});
      await control.goto(origin + "/docs/models/rollback/");
      await control.locator("#lesson-small").check();
      await control.locator("#lesson-run").click();
      await control.locator("#lesson-result").filter({hasText:"This question remains unresolved."}).waitFor();
      const evidence = JSON.parse(await control.locator("#lesson-evidence").textContent());
      assert.equal(evidence.ok ? evidence.report.outcome : evidence.error.kind, "cutoff");
      await control.close();
      results.push({browser:engine.name(), version:browser.version(), trials,
        wasmBytesAtReadyAndResults:memory, oneUnit:"cutoff"});
    } finally {
      await browser.close();
    }
  }
} finally {
  server.close();
}
await fs.writeFile(destination, JSON.stringify({metadata, results}, null, 2) + "\n", {flag:"wx"});

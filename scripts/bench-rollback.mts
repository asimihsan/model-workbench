import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import fs from "node:fs/promises";
import {createRequire} from "node:module";
import os from "node:os";
import path from "node:path";
import {serveSite} from "./site-server.mjs";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type { OrdinaryCheckReply } from "@workbench/ordinary-check-reply";
import {guidedJourney, observeWorker} from "./rollback-benchmark-page.mts";

const require = createRequire(new URL("../crates/web/bridge/package.json", import.meta.url));
const {chromium, webkit}: typeof playwright = require("@playwright/test");
const [site, revision, destination] = process.argv.slice(2);
assert(site && revision && destination);
assert.match(revision, /^[a-f0-9]{40}$/);
const root = path.resolve(site);
const read = (file: string) => fs.readFile(path.join(root, file));
const hash = (bytes: string | Buffer) => createHash("sha256").update(bytes).digest("hex");
const manifest = await read("build.json");
const files: Record<string, string> = {};
for (const file of await fs.readdir(root, {recursive:true})) {
  const entry = await fs.lstat(path.join(root, file));
  if (entry.isDirectory()) continue;
  assert(entry.isFile(), file);
  if (file !== "build.json") files[file.split(path.sep).join("/")] = hash(await read(file));
}
assert.deepEqual(JSON.parse(manifest.toString("utf8")), {revision, files}, "Unexpected site revision or contents");
const build = JSON.parse((await read("workbench/build.json")).toString("utf8"));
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
  pageHarness:hash(await fs.readFile(new URL("./rollback-benchmark-page.mts", import.meta.url))),
  probe:hash(capacitySource),
  wasm:files["workbench/pkg/engine_bg.wasm"], cpu:os.cpus()[0]?.model,
  cores:os.availableParallelism(), os:os.release(), node:process.version,
  playwright:require("@playwright/test/package.json").version,
};

const {server, origin} = await serveSite(root);
const results = [];
try {
  for (const engine of [chromium, webkit]) {
    const browser = await engine.launch();
    try {
      const trials = [];
      let memory: (number | null)[] | undefined;
      for (let i = 0; i <= 30; i++) {
        const probe = i === 30;
        console.error(engine.name(), probe ? "memory probe" : "trial " + (i + 1));
        const page = await browser.newPage({viewport});
        if (probe) {
          await page.route("**/workbench/capacity-worker.mjs", route =>
            route.fulfill({body:capacitySource, contentType:"text/javascript"}));
        }
        await page.addInitScript(observeWorker, probe);
        await page.goto(origin + "/docs/models/rollback/");
        await page.locator("#rollback-lesson").waitFor({state:"visible"});
        const {rows, samples} = await page.evaluate(guidedJourney, model);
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
          assert(memory.every(bytes => typeof bytes === "number" && Number.isSafeInteger(bytes) && bytes > 0));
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
      const evidence: OrdinaryCheckReply = JSON.parse(await control.locator("#lesson-evidence").textContent() ?? "");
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

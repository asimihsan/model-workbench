import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFileSync, readdirSync} from "node:fs";
import {readFile} from "node:fs/promises";
import {createServer} from "node:http";
import {join} from "node:path";
import {gzipSync} from "node:zlib";
import {chromium, webkit} from "@playwright/test";
import {selectionCases} from "./fairness-selection-cases.mjs";

const [generated, reportCorpus, ...distributions] = process.argv.slice(2);
assert.equal(distributions.length, 2, "pass the default and fallback browser packages");
const sums = data => createHash("sha256").update(data).digest("hex");
const reports = (await readFile(reportCorpus, "utf8")).trimEnd().split("\n").map(line => JSON.parse(line));
const packages = await Promise.all(distributions.map(async distribution => ({
  stamp: JSON.parse(await readFile(join(distribution, "build.json"), "utf8")),
  distribution,
  files: new Map(),
})));
assert.equal(packages[0].stamp.revision, packages[1].stamp.revision, "browser packages must share a revision");
assert.notEqual(packages[0].stamp.artifacts_sha256["pkg/engine_bg.wasm"],
  packages[1].stamp.artifacts_sha256["pkg/engine_bg.wasm"], "expected different solver binaries");
const fixtures = new Map();
for (const file of ["parse.mjs", "validate.mjs", "report-validate.mjs"]) {
  fixtures.set(file, await readFile(join(generated, file)));
}
const corpus = JSON.stringify({requests: selectionCases, reports});
const harness = await readFile(new URL("./browser-fairness-fixture.mjs", import.meta.url));
const policies = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; connect-src 'self'";

function packageAsset(profile, file) {
  const {stamp, distribution, files} = packages[profile];
  const expected = stamp.artifacts_sha256[file];
  if (!expected) return;
  if (!files.has(file)) {
    const bytes = readFileSync(join(distribution, file));
    assert.equal(sums(bytes), expected, `stale browser asset: ${distribution}/${file}`);
    files.set(file, bytes);
  }
  return files.get(file);
}

function route(path) {
  if (path === "/fixture/corpus") return ["application/json", corpus];
  if (path.startsWith("/fixture/")) {
    const file = fixtures.get(path.slice("/fixture/".length));
    if (file) return ["text/javascript", file];
  }
  const profile = /^\/p([01])\/(.*)$/.exec(path);
  if (!profile) return;
  const [, index, file] = profile;
  if (file === "") return ["text/html", '<meta charset="utf-8"><title>Fairness contract fixture</title>'];
  if (file === "browser-fairness-fixture.mjs") return ["text/javascript", harness];
  if (!/^(?:pkg\/)?[\w-]+\.(?:js|wasm)$/.test(file)) return;
  const bytes = packageAsset(Number(index), file);
  if (bytes) return [file.endsWith(".wasm") ? "application/wasm" : "text/javascript", bytes];
}

const server = createServer((request, response) => {
  let asset;
  try {
    asset = route(new URL(request.url, "http://localhost").pathname);
  } catch (error) {
    if (error.code !== "ENOENT") throw error;
  }
  if (!asset) return response.writeHead(404).end();
  response.writeHead(200, {
    "Content-Type": asset[0], "Content-Security-Policy": policies, "Cache-Control": "no-store",
  }).end(asset[1]);
});

function treeRss(pid) {
  const pending = [pid];
  const seen = new Set();
  let kib = 0;
  while (pending.length) {
    const child = pending.pop();
    if (seen.has(child)) continue;
    seen.add(child);
    const proc = `/proc/${child}`;
    try {
      const status = readFileSync(join(proc, "status"), "utf8");
      kib += Number(/^VmRSS:\s+(\d+)\s+kB/m.exec(status)?.[1] ?? 0);
      for (const task of readdirSync(join(proc, "task"))) {
        const children = readFileSync(join(proc, "task", task, "children"), "utf8").trim();
        if (children) pending.push(...children.split(/\s+/).map(Number));
      }
    } catch (error) {
      if (error.code !== "ENOENT" && error.code !== "ESRCH") throw error;
    }
  }
  return kib;
}

await new Promise((resolve, reject) => server.listen(0, "127.0.0.1", resolve).once("error", reject));
const origin = `http://127.0.0.1:${server.address().port}`;
async function sample(browserType, profile, mode, policy) {
  const browserServer = await browserType.launchServer();
  let rssKiB = null;
  const memory = () => { rssKiB = Math.max(rssKiB ?? 0, treeRss(browserServer.process().pid)); };
  const timer = process.platform === "linux" ? setInterval(memory, 20) : undefined;
  try {
    const browser = await browserType.connect(browserServer.wsEndpoint());
    const page = await browser.newPage();
    const errors = [];
    await page.exposeFunction("recordViolation", message => errors.push(message));
    await page.addInitScript(() => {
      document.addEventListener("securitypolicyviolation", event => void recordViolation(event.violatedDirective));
    });
    page.on("pageerror", error => errors.push(error.message));
    page.context().on("request", request => {
      if (!request.url().startsWith(origin + "/")) errors.push(`offline request: ${request.url()}`);
    });
    await page.goto(`${origin}/p${profile}/`);
    const measured = await page.evaluate(async ({origin, profile, mode}) => {
      const fixture = await import(`${origin}/p${profile}/browser-fairness-fixture.mjs`);
      return fixture.runFixture(mode, false);
    }, {origin, profile, mode});
    if (timer) {
      memory();
      clearInterval(timer);
      assert.ok(rssKiB > 0, "failed to sample browser process memory");
    }
    if (policy) {
      await page.evaluate(async ({origin, profile}) => {
        const fixture = await import(`${origin}/p${profile}/browser-fairness-fixture.mjs`);
        await fixture.verifyPolicy();
      }, {origin, profile});
    }
    assert.deepEqual(errors, []);
    return {browser: browser.version(), ...measured, sampledPeakRssKiB: rssKiB};
  } finally {
    clearInterval(timer);
    await browserServer.close();
  }
}

try {
  const assets = Object.fromEntries(Array.from(fixtures, ([file, bytes]) =>
    [file, {bytes: bytes.length, gzipBytes: gzipSync(bytes).length, sha256: sums(bytes)}]));
  console.log(JSON.stringify({bindings: assets}));
  for (const [profile, {distribution, stamp}] of packages.entries()) {
    const wasm = packageAsset(profile, "pkg/engine_bg.wasm");
    assert.ok(wasm, "package omits the WASM engine");
    console.log(JSON.stringify({profile, distribution, revision: stamp.revision, dirty: stamp.working_copy_dirty,
      engineBytes: wasm.length, engineSha256: sums(wasm)}));
    for (const [engine, browserType] of [["Chromium", chromium], ["WebKit", webkit]]) {
      for (let repeat = 0; repeat < 3; repeat++) {
        const modes = repeat === 1 ? ["bindings", "baseline"] : ["baseline", "bindings"];
        for (const mode of modes) {
          const measurements = await sample(browserType, profile, mode, mode === "bindings" && repeat === 0);
          console.log(JSON.stringify({profile, engine, mode, repeat, ...measurements}));
        }
      }
    }
  }
} finally {
  server.close();
}

import assert from "node:assert/strict";
import {readFile, readdir} from "node:fs/promises";
import {createServer} from "node:http";
import {join} from "node:path";
import {gzipSync} from "node:zlib";
import {chromium, webkit} from "@playwright/test";
import {treeRss} from "./browser-rss.mjs";
import {checkRoots, readCases} from "./check-binding-roots.mjs";
import {bindingDirectory, readBindingPackage} from "./check-package-assets.mjs";

const [revision, generated, corpus, defaultDist, fallbackDist, ...extra] = process.argv.slice(2);
assert.ok(revision && /^[a-f0-9]{40}$/.test(revision) && generated && corpus && defaultDist && fallbackDist &&
  extra.length === 0, "Usage: check-packaged-bindings.mjs REVISION GENERATED CORPUS DEFAULT_DIST FALLBACK_DIST");
const roots = Object.keys(checkRoots);
const cases = await readCases(corpus);
for (const root of roots) {
  assert.ok(cases.some(entry => entry.root === root && entry.expected === true && entry.producer_case),
    `missing native producer output for ${root}`);
}
const loader = "load-check-validator.mjs";
const expectedFiles = new Map(await Promise.all((await readdir(generated)).sort().map(async name =>
  [name, await readFile(join(generated, name))])));
const packages = new Map([
  ["default", await readBindingPackage(defaultDist, revision, expectedFiles)],
  ["fallback", await readBindingPackage(fallbackDist, revision, expectedFiles)],
]);
assert.ok(!packages.get("default").get("pkg/engine_bg.wasm").equals(packages.get("fallback").get("pkg/engine_bg.wasm")),
  "expected different solver builds");

const policies = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'";
const server = createServer((request, response) => {
  const match = /^\/(default|fallback)\/(.*)$/.exec(request.url);
  if (!match) return response.writeHead(404).end();
  const [, profile, name] = match;
  const html = !name;
  const body = html ? '<meta charset="utf-8"><title>Packaged check contracts</title>' :
    packages.get(profile).get(name);
  if (!body) return response.writeHead(404).end();
  response.writeHead(200, {
    "Content-Type": html ? "text/html" : name.endsWith(".wasm") ? "application/wasm" : "text/javascript",
    "Content-Security-Policy": policies, "Cache-Control": "no-store",
  }).end(body);
});

const model = `model Counter {
  var done: Bool
  init { not done }
  action finish() when not done { done := true }
  invariant Pending = not done
  invariant WellTyped = done or not done
  scenario S {}
  check Pending in S
  check WellTyped in S
}`;
const request = JSON.stringify({
  operation: "study_safety_batch", source: model, solver: "exhaustive", share_safety: true,
  filters: {scenarios: ["S"], properties: ["Pending", "WellTyped"]}, work_limit: "5000",
});

async function sample(browserType, entry, family) {
  const browserServer = await browserType.launchServer();
  let sampledPeakRssKiB = null;
  const memory = () => {
    sampledPeakRssKiB = Math.max(sampledPeakRssKiB ?? 0, treeRss(browserServer.process().pid));
  };
  const timer = process.platform === "linux" ? setInterval(memory, 20) : undefined;
  try {
    const browser = await browserType.connect(browserServer.wsEndpoint());
    const page = await browser.newPage();
    const requested = [];
    const errors = [];
    page.on("request", message => requested.push(message.url()));
    page.on("pageerror", error => errors.push(error.message));
    await page.addInitScript(() => {
      globalThis.bindingCspViolations = [];
      document.addEventListener("securitypolicyviolation", event => {
        globalThis.bindingCspViolations.push(event.violatedDirective);
      });
    });
    await page.goto(entry);
    const grown = await page.evaluate(async ({entry, family, loader, bindingDirectory, inputs, request}) => {
      const start = performance.now();
      const engine = await import(entry + "pkg/engine.js");
      await engine.default();
      const engineStartupMs = performance.now() - start;
      const loadStart = performance.now();
      let validate;
      if (family !== null) {
        const {loadCheckValidator} = await import(`${entry}${bindingDirectory}/${loader}`);
        validate = await loadCheckValidator(family);
      }
      const bindingStartupMs = validate ? performance.now() - loadStart : 0;
      const begin = performance.now();
      let validationMs = 0;
      let checked = 0;
      for (let call = 0; call < 32; call++) {
        const {ok, report} = JSON.parse(engine.execute(request));
        if (ok !== true || report.kind !== "study_safety_batch_v1" || report.rows.length !== 2 ||
          report.rows[0].check.result.verdict !== "violation" || report.rows[1].check.result.verdict !== "holds") {
          throw new Error("packaged engine returned the wrong shared study result");
        }
        if (validate) {
          const startValidation = performance.now();
          for (const {text, expected} of inputs) {
            if (validate(JSON.parse(text)) !== expected) throw new Error(`${family}: producer report disagreed`);
            checked++;
          }
          if (family === "study-safety-batch-v1") {
            if (!validate(report)) throw new Error("packaged study binding disagreed with its WASM producer");
            checked++;
          }
          validationMs += performance.now() - startValidation;
        }
      }
      return {engineStartupMs, bindingStartupMs, workloadMs: performance.now() - begin, validationMs,
        engineCalls: 32, validations: checked};
    }, {entry, family, loader, bindingDirectory, inputs: cases.filter(entry => entry.root === family), request});
    const allowed = [entry, entry + "pkg/engine.js", entry + "pkg/engine_bg.wasm"];
    if (family) allowed.push(`${entry}${bindingDirectory}/${loader}`, `${entry}${bindingDirectory}/${family}.mjs`);
    assert.deepEqual(requested.sort(), allowed.sort(), "packaged browser fetched an unexpected binding family");
    assert.deepEqual(await page.evaluate(() => globalThis.bindingCspViolations), []);
    assert.deepEqual(errors, []);
    if (timer) {
      memory();
      assert.ok(sampledPeakRssKiB > 0, "failed to sample browser process memory");
    }
    return {...grown, sampledPeakRssKiB};
  } finally {
    clearInterval(timer);
    await browserServer.close();
  }
}

await new Promise((resolve, reject) => server.listen(0, "127.0.0.1", resolve).once("error", reject));
const origin = `http://127.0.0.1:${server.address().port}`;
try {
  const sizes = Object.fromEntries(Array.from(expectedFiles, ([name, bytes]) =>
    [name, {bytes: bytes.length, gzipBytes: gzipSync(bytes).length}]));
  console.log(JSON.stringify({revision, bindingFiles: sizes}));
  for (const profile of packages.keys()) {
    for (const browser of [chromium, webkit]) {
      for (let repeat = 0; repeat < 3; repeat++) {
        const modes = [null, ...roots];
        if (repeat === 1) modes.reverse();
        for (const family of modes) {
          console.log(JSON.stringify({revision, profile, browser: browser.name(), repeat, family,
            ...await sample(browser, `${origin}/${profile}/`, family)}));
        }
      }
    }
  }
} finally {
  server.close();
}

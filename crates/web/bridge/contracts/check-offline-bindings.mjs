import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {createServer} from "node:http";
import {join} from "node:path";
import {gzipSync} from "node:zlib";
import {chromium, webkit} from "@playwright/test";
import {checkRoots, readCases} from "./check-binding-roots.mjs";

const [directory, corpus] = process.argv.slice(2);
assert.ok(directory && corpus, "Usage: check-offline-bindings.mjs GENERATED CORPUS");
const roots = Object.keys(checkRoots);
const cases = (await readCases(corpus)).filter(entry => Object.hasOwn(checkRoots, entry.root));
for (const root of roots) {
  assert.deepEqual(new Set(cases.filter(entry => entry.root === root).map(entry => entry.expected)),
    new Set([true, false]), `missing browser decisions for ${root}`);
}
const assets = new Map();
const loader = "load-check-validator.mjs";
assets.set(`/${loader}`, await readFile(join(directory, loader)));
for (const root of roots) {
  const bytes = await readFile(join(directory, `${root}.mjs`));
  assets.set(`/${root}.mjs`, bytes);
  console.log(JSON.stringify({root, bytes: bytes.length, gzipBytes: gzipSync(bytes).length}));
}

const server = createServer((request, response) => {
  const html = request.url === "/";
  const body = html ? '<meta charset="utf-8"><title>Offline report contracts</title>' : assets.get(request.url);
  if (!body) return response.writeHead(404).end();
  response.writeHead(200, {
    "Content-Type": html ? "text/html" : "text/javascript",
    "Content-Security-Policy": "default-src 'none'; script-src 'self'",
    "Cache-Control": "no-store",
  }).end(body);
});
await new Promise((ready, reject) => server.listen(0, "127.0.0.1", ready).once("error", reject));
const origin = `http://127.0.0.1:${server.address().port}`;

try {
  for (const browserType of [chromium, webkit]) {
    const browser = await browserType.launch();
    try {
      const measurements = [];
      for (const root of roots) {
        const page = await browser.newPage();
        const requested = [];
        page.on("request", request => requested.push(request.url()));
        await page.addInitScript(() => {
          globalThis.bindingCspViolations = [];
          document.addEventListener("securitypolicyviolation", event => {
            globalThis.bindingCspViolations.push(event.violatedDirective);
          });
        });
        await page.goto(origin);
        const entry = `${origin}/${loader}`;
        await page.evaluate(async entry => {
          await import(entry);
        }, entry);
        assert.deepEqual(requested, [`${origin}/`, entry], "loading the entry fetched a validator");
        const measurement = await page.evaluate(async ({root, inputs, entry}) => {
          const {loadCheckValidator} = await import(entry);
          const start = performance.now();
          const validate = await loadCheckValidator(root);
          const importMs = performance.now() - start;
          const validationStart = performance.now();
          for (const {text, expected} of inputs) {
            if (validate(JSON.parse(text)) !== expected) throw new Error(`${root}: validation disagreed`);
          }
          return {root, importMs, validationMs: performance.now() - validationStart, cases: inputs.length};
        }, {root, inputs: cases.filter(entry => entry.root === root), entry});
        assert.deepEqual(requested, [`${origin}/`, entry, `${origin}/${root}.mjs`]);
        assert.deepEqual(await page.evaluate(() => globalThis.bindingCspViolations), []);
        measurements.push(measurement);
        await page.close();
      }
      console.log(JSON.stringify({browser: browserType.name(), version: browser.version(), measurements}));
    } finally {
      await browser.close();
    }
  }
} finally {
  server.close();
}

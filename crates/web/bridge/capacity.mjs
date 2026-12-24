import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import http from "node:http";
import { tmpdir } from "node:os";
import path from "node:path";
import { chromium, webkit } from "@playwright/test";

const KiB = 1024;
const MiB = KiB * KiB;
const releaseLimit = Number(await readFile(new URL("../../../source-limit.bytes", import.meta.url), "utf8"));
assert(Number.isSafeInteger(releaseLimit) && releaseLimit >= 4 * KiB, "invalid shared source limit");
const releaseSizes = [4, 16, 64].map(size => size * KiB).filter(size => size < releaseLimit);
const modes = {
  release: { sizes: [...releaseSizes, releaseLimit], memory: 512 * MiB, timeout: 30_000 },
  baseline: { sizes: [4 * KiB], memory: 128 * MiB, timeout: 15_000 },
  product: { sizes: [4, 16, 64, 256].map(size => size * KiB), memory: 512 * MiB, timeout: 30_000 },
  stress: { sizes: [MiB], memory: 2 * MiB * KiB, timeout: 90_000 },
};

function dense(size) {
  let source = "model T {\n  enum E { a, b, c }\n  var x: E\n  var s: Set<E>\n  var m: TotalMap<E,E>\n  init { x == a and s == {} and m == {a:a,b:b,c:c} }\n";
  const tail = "  predicate I = true\n  scenario S { }\n  find instance I in S\n}\n";
  for (let index = 0; ; index++) {
    const line = `  fn f${index}(e: E): Bool = (e in s or x == e) and (x != b or not (e in s)) and (put(m,e,x)[a] == a or m == {a:a,b:b,c:c})\n`;
    if (source.length + tail.length + line.length > size) break;
    source += line;
  }
  source += tail;
  assert(Buffer.byteLength(source) <= size && Buffer.byteLength(source) > size - 120);
  return source;
}

function fixtures(mode) {
  const limit = mode.sizes.at(-1);
  const cases = mode.sizes.map(size => ({ name: `dense-${size / KiB}KiB`, source: dense(size), accepted: true }));
  const head = "model T { init { true } predicate I = true scenario S { } find instance I in S } // ";
  const available = limit - Buffer.byteLength(head);
  const exact = head + "λ".repeat(Math.floor(available / 2)) + " ".repeat(available % 2);
  assert.equal(Buffer.byteLength(exact), limit);
  return cases.concat([
    { name: "exact-utf8", source: exact, accepted: true },
    { name: "over-utf8", source: exact + " ", accepted: false },
  ]);
}

function invoke(executable, args, mode, input) {
  const result = spawnSync(executable, args, { encoding: "utf8", input, timeout: mode.timeout });
  if (result.error) throw result.error;
  assert(result.signal === null, `${executable} terminated by ${result.signal}`);
  return result;
}

const digest = bytes => createHash("sha256").update(bytes).digest("hex");

async function nativeEvidence(fixture, mode, native, cli, directory) {
  const { name, source, accepted } = fixture;
  const request = JSON.stringify({ operation: "check", source, scenario: "S", property: "I" });
  const wire = invoke(native, [], mode, request);
  assert.equal(wire.status, 0, wire.stderr);
  const { response, elapsedMs, peakRssKiB } = JSON.parse(wire.stdout);
  assert(peakRssKiB > 0 && peakRssKiB * KiB <= mode.memory, `${name} native RSS ${peakRssKiB} KiB`);
  assert(elapsedMs > 0 && elapsedMs <= mode.timeout, `${name} native elapsed ${elapsedMs} ms`);
  assert.equal(response.ok, accepted, `${name}: ${JSON.stringify(response)}`);
  const file = path.join(directory, `${name}.model`);
  await writeFile(file, source);
  const checked = invoke(cli, ["check", file, "--scenario", "S", "--property", "I"], mode);
  assert.equal(checked.status, accepted ? 0 : 3, `${name} CLI: ${checked.stderr}`);
  let cliEvidence;
  if (accepted) {
    const report = response.report;
    assert.equal(report.outcome, "instance_found");
    const { work, states, named_edges } = report.stats;
    const lines = checked.stdout.split(/\r?\n/);
    assert(lines.includes("model=T scenario=S property=I"), checked.stdout);
    assert(lines.includes(`verdict=instance-found work=${work} states=${states} named_edges=${named_edges}`), checked.stdout);
    cliEvidence = { verdict: "instance-found", work, states, namedEdges: named_edges };
  } else {
    const limit = mode.sizes.at(-1);
    assert.equal(response.error.kind, "cutoff");
    assert.equal(response.error.message, `source exceeds ${limit} bytes`);
    assert(checked.stderr.includes(`exceeds ${limit} bytes`), checked.stderr);
    cliEvidence = { verdict: "cutoff", limitBytes: limit };
  }
  return {
    name, request, response,
    bytes: Buffer.byteLength(source),
    sourceSha256: digest(source),
    elapsedMs, peakRssKiB,
    cli: { exitCode: checked.status, ...cliEvidence },
  };
}

async function browserEvidence(engine, url, cases, mode) {
  const browser = await engine.launch();
  try {
    const page = await browser.newPage();
    await page.goto(url);
    const samples = [];
    for (const fixture of cases) {
      const { request, name } = fixture;
      const sample = await page.evaluate(({ request, name, timeoutMs }) => new Promise((resolve, reject) => {
        const worker = new Worker("./capacity-worker.mjs", { type: "module" });
        const timeout = setTimeout(() => finish(new Error(`${name} Worker timed out`)), timeoutMs);
        let readyBytes;
        let resultBytes;
        let started;
        function finish(error, value) {
          clearTimeout(timeout);
          worker.terminate();
          if (error) reject(error);
          else resolve(value);
        }
        worker.onerror = event => finish(new Error(event.message));
        worker.onmessage = event => {
          const message = JSON.parse(event.data);
          if (message.type === "memory-sample" && message.requestType === "ready") readyBytes = message.wasmBytes;
          if (message.type === "memory-sample" && message.requestType === "result" && message.id === name) resultBytes = message.wasmBytes;
          if (message.type === "ready") {
            started = performance.now();
            worker.postMessage(JSON.stringify({ id: name, revision: name, request }));
          }
          if (message.type === "result" && message.id === name && message.revision === name) {
            finish(null, { response: JSON.parse(message.response), readyBytes, resultBytes, elapsedMs: performance.now() - started });
          }
          if (message.type === "error") finish(new Error(message.message));
        };
      }), { request, name, timeoutMs: mode.timeout });
      assert.deepEqual(sample.response, fixture.response, `${engine.name()} ${name}`);
      assert(sample.readyBytes > 0 && sample.resultBytes >= sample.readyBytes && sample.resultBytes % 65536 === 0, `${engine.name()} ${name} missing WASM memory`);
      assert(sample.resultBytes <= mode.memory, `${engine.name()} ${name} allocated ${sample.resultBytes} WASM bytes`);
      assert(sample.elapsedMs >= 0 && sample.elapsedMs <= mode.timeout, `${engine.name()} ${name} elapsed ${sample.elapsedMs} ms`);
      delete sample.response;
      samples.push({ name, ...sample });
    }
    return { version: browser.version(), samples };
  } finally {
    await browser.close();
  }
}

async function main() {
  const [kind, dist, native, cli] = process.argv.slice(2);
  assert(Object.hasOwn(modes, kind) && dist && native && cli,
    "usage: capacity.mjs baseline|release|product|stress WEB_DIST NATIVE_PROBE WORKBENCH_CLI");
  const mode = modes[kind];
  const directory = await mkdtemp(path.join(tmpdir(), "workbench-capacity-"));
  try {
    const cases = [];
    for (const item of fixtures(mode)) cases.push(await nativeEvidence(item, mode, native, cli, directory));
    const assets = new Map([
      ["/", ["text/html", Buffer.from("<!doctype html><title>Workbench capacity</title>")]],
      ["/capacity-worker.mjs", ["text/javascript", await readFile(new URL("./capacity-worker.mjs", import.meta.url))]],
    ]);
    for (const name of ["engine-worker.js", "engine.js", "engine_bg.wasm"]) {
      assets.set(`/pkg/${name}`, [name.endsWith(".wasm") ? "application/wasm" : "text/javascript", await readFile(path.join(dist, "pkg", name))]);
    }
    const server = http.createServer((request, response) => {
      const asset = assets.get(request.url);
      if (!asset) return response.writeHead(404).end();
      const [type, content] = asset;
      response.writeHead(200, { "Content-Type": type, "Cache-Control": "no-store" }).end(content);
    });
    try {
      await new Promise((resolve, reject) => server.once("error", reject).listen(0, "127.0.0.1", resolve));
      const url = `http://127.0.0.1:${server.address().port}/`;
      const browsers = {};
      for (const engine of [chromium, webkit]) browsers[engine.name()] = await browserEvidence(engine, url, cases, mode);
      console.log(JSON.stringify({
        mode: kind,
        limits: mode,
        artifacts: {
          nativeProbe: digest(await readFile(native)),
          cli: digest(await readFile(cli)),
          browser: Object.fromEntries([...assets].map(([name, [, bytes]]) => [name, digest(bytes)])),
        },
        native: cases.map(({ request, response, ...sample }) => ({ ...sample, responseSha256: digest(JSON.stringify(response)) })),
        browsers,
      }, null, 2));
    } finally {
      server.close();
    }
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
}

await main();

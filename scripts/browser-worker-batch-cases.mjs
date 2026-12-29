import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";

export function registerWorkerBatchCases({ test, expect, ready }) {
  const path = process.env.WORKBENCH_BROWSER_BATCH_FIXTURE;
  if (!path) {
    if (process.env.WORKBENCH_BROWSER_BATCH_PARITY === "1") {
      throw new Error("missing native browser worker batch fixtures");
    }
    return;
  }
  const fixtures = JSON.parse(readFileSync(path, "utf8"));
  const requests = fixtures.map(({ request }) => request);
  const revision = createHash("sha256").update(JSON.stringify(requests)).digest("hex");
  const buildRevision = process.env.WORKBENCH_BROWSER_BATCH_REVISION;
  if (!/^[a-f0-9]{40}$/.test(buildRevision ?? "")) {
    throw new Error("missing exact browser worker batch build revision");
  }

  test("ordered batch of one and two browser workers matches native results", async ({ page }) => {
    test.setTimeout(120_000);
    expect(fixtures).toHaveLength(10);
    await ready(page);
    const metadata = await page.request.get(new URL("build.json", page.url()).href);
    expect(metadata.ok()).toEqual(true);
    const build = await metadata.json();
    expect([build.schema_version, build.revision, build.working_copy_dirty])
      .toEqual([1, buildRevision, false]);
    for (const name of ["pkg/engine-worker.js", "pkg/engine.js", "pkg/engine_bg.wasm"]) {
      const asset = await page.request.get(new URL(name, page.url()).href);
      expect(asset.ok()).toEqual(true);
      expect(createHash("sha256").update(await asset.body()).digest("hex"))
        .toEqual(build.artifacts_sha256[name]);
    }
    for (const lanes of [1, 2]) {
      const rows = await page.evaluate(async ({ lanes, requests, revision }) => {
        const workers = Array.from({ length: lanes }, () =>
          new Worker("./pkg/engine-worker.js", { type: "module" }));
        let rejectBatch;
        const failure = new Promise((_, reject) => { rejectBatch = reject; });
        const stop = error => {
          for (const worker of workers) worker.terminate();
          rejectBatch(error);
        };
        const timer = setTimeout(() => stop(new Error("browser worker batch timed out")), 90_000);
        const pending = new Map();

        function submit(index) {
          const worker = workers[index % lanes];
          const id = String(index);
          pending.set(index, new Promise(resolve => {
            let started = false;
            let finished = false;
            worker.onerror = event => stop(new Error(event.message));
            worker.onmessage = ({ data }) => {
              try {
                const message = JSON.parse(data);
                if (message.type === "ready") return;
                if (message.id !== id || message.revision !== revision || finished) {
                  throw new Error("unexpected browser worker reply identity");
                }
                if (message.type === "started" && !started) {
                  started = true;
                } else if (message.type === "result" && started) {
                  const row = JSON.parse(message.response);
                  finished = true;
                  resolve(row);
                } else {
                  throw new Error(message.message ?? "unexpected browser worker reply");
                }
              } catch (error) {
                stop(error);
              }
            };
            worker.postMessage(JSON.stringify({ id, revision, request: requests[index] }));
          }));
        }

        try {
          return await Promise.race([failure, (async () => {
            const ordered = [];
            for (let index = 0; index < lanes; index++) submit(index);
            for (let index = 0; index < requests.length; index++) {
              ordered.push(await pending.get(index));
              pending.delete(index);
              if (index + lanes < requests.length) submit(index + lanes);
            }
            return ordered;
          })()]);
        } finally {
          clearTimeout(timer);
          for (const worker of workers) worker.terminate();
        }
      }, { lanes, requests, revision });
      expect(rows, `${lanes} worker lanes preserve every native report`).toEqual(
        fixtures.map(({ expected }) => expected),
      );
    }
  });
}

import { createHash } from "node:crypto";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {WorkerRequest} from "@workbench/worker-request";
import {readNativeFixtures} from "./browser-native-fixtures.mjs";

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  ready(page: Page): Promise<void>;
}

export function registerWorkerBatchCases({ test, expect, ready }: Hooks) {
  const path = process.env["WORKBENCH_BROWSER_BATCH_FIXTURE"];
  if (!path) {
    if (process.env["WORKBENCH_BROWSER_BATCH_PARITY"] === "1") {
      throw new Error("missing native browser worker batch fixtures");
    }
    return;
  }
  const fixtures = readNativeFixtures(path);
  const requests = fixtures.map(({ request }) => request);
  const revision = createHash("sha256").update(JSON.stringify(requests)).digest("hex");
  const buildRevision = process.env["WORKBENCH_BROWSER_BATCH_REVISION"];
  if (!/^[a-f0-9]{40}$/.test(buildRevision ?? "")) {
    throw new Error("missing exact browser worker batch build revision");
  }

  test("ordered batch of one and two browser workers matches native results", async ({ page }) => {
    test.setTimeout(120_000);
    expect(fixtures).toHaveLength(10);
    await ready(page);
    const metadata = await page.request.get(new URL("build.json", page.url()).href);
    expect(metadata.ok()).toEqual(true);
    const build: unknown = await metadata.json();
    if (typeof build !== "object" || build === null ||
        !("schema_version" in build) || !("revision" in build) || !("working_copy_dirty" in build) ||
        !("artifacts_sha256" in build) || typeof build.artifacts_sha256 !== "object" ||
        build.artifacts_sha256 === null) throw new Error("invalid browser Worker batch build metadata");
    expect([build.schema_version, build.revision, build.working_copy_dirty])
      .toEqual([1, buildRevision, false]);
    for (const name of ["pkg/engine-worker.js", "pkg/engine.js", "pkg/engine_bg.wasm",
      "pkg/validate-worker-response.mjs"]) {
      const asset = await page.request.get(new URL(name, page.url()).href);
      expect(asset.ok()).toEqual(true);
      const expectedHash: unknown = Object.getOwnPropertyDescriptor(build.artifacts_sha256, name)?.value;
      expect(typeof expectedHash).toBe("string");
      expect(createHash("sha256").update(await asset.body()).digest("hex")).toEqual(expectedHash);
    }
    for (const lanes of [1, 2]) {
      const rows = await page.evaluate(async ({ lanes, requests, revision }) => {
        const validatorUrl = new URL("./pkg/validate-worker-response.mjs", location.href).href;
        const {default: validate}: typeof import("@workbench/validate-worker-response") = await import(validatorUrl);
        const workers = Array.from({ length: lanes }, () =>
          new Worker("./pkg/engine-worker.js", { type: "module" }));
        let rejectBatch: ((error: unknown) => void) | undefined;
        const failure = new Promise<never>((_, reject) => { rejectBatch = reject; });
        const stop = (error: unknown) => {
          for (const worker of workers) worker.terminate();
          rejectBatch?.(error);
        };
        const timer = setTimeout(() => stop(new Error("browser worker batch timed out")), 90_000);
        const pending = new Map<number, Promise<unknown>>();

        function submit(index: number) {
          const worker = workers[index % lanes];
          const request = requests[index];
          if (!worker || request === undefined) throw new Error(`missing browser Worker lane for request ${index}`);
          const id = String(index);
          const envelope = {id, revision, request} satisfies WorkerRequest;
          pending.set(index, new Promise<unknown>(resolve => {
            let started = false;
            let finished = false;
            worker.onerror = event => stop(new Error(event.message));
            worker.onmessage = ({ data }: MessageEvent<string>) => {
              try {
                const message: unknown = JSON.parse(data);
                if (!validate(message)) throw new Error("invalid browser Worker batch response");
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
                  throw new Error(message.type === "error" ? message.message : "unexpected browser worker reply");
                }
              } catch (error) {
                stop(error);
              }
            };
            worker.postMessage(JSON.stringify(envelope));
          }));
        }

        try {
          return await Promise.race([failure, (async () => {
            const ordered: unknown[] = [];
            for (let index = 0; index < lanes; index++) submit(index);
            for (let index = 0; index < requests.length; index++) {
              const response = pending.get(index);
              if (!response) throw new Error(`missing browser Worker batch reply ${index}`);
              ordered.push(await response);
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

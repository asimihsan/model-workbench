import {existsSync, readFileSync} from "node:fs";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {WorkerRequest} from "@workbench/worker-request";

interface Fixture {
  request: string;
  expected: unknown;
}

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  ready(page: Page): Promise<void>;
}

const fixturePath = new URL("../target/browser-native-fixtures.json", import.meta.url);

function readFixtures(): Fixture[] {
  const input: unknown = JSON.parse(readFileSync(fixturePath, "utf8"));
  if (!Array.isArray(input)) throw new Error("native fixtures must be an array");
  return input.map((value: unknown, index) => {
    if (typeof value !== "object" || value === null ||
        !("request" in value) || typeof value.request !== "string" || !("expected" in value)) {
      throw new Error(`invalid native parity fixture ${index}`);
    }
    return {request: value.request, expected: value.expected};
  });
}

async function runWorker({requests, fresh}: {requests: string[]; fresh: boolean}): Promise<unknown[]> {
  const validatorUrl = new URL("./pkg/validate-worker-response.mjs", location.href).href;
  const {default: validate}: typeof import("@workbench/validate-worker-response") = await import(validatorUrl);
  const worker = new Worker("./pkg/engine-worker.js", {type: "module"});
  try {
    const replies: unknown[] = [];
    for (const [index, request] of requests.entries()) {
      const id = fresh ? "1" : String(index);
      const envelope = {id, revision: id, request} satisfies WorkerRequest;
      replies.push(await new Promise<unknown>((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error("native parity timeout")), 30_000);
        worker.onerror = event => {
          clearTimeout(timer);
          reject(new Error(event.message));
        };
        worker.onmessage = ({data}: MessageEvent<string>) => {
          try {
            const packet: unknown = JSON.parse(data);
            if (!validate(packet)) throw new Error("invalid native parity Worker response");
            if (packet.type === "ready") return;
            if (packet.type === "error" && !("id" in packet)) throw new Error(packet.message);
            if (packet.id !== id || packet.revision !== id) return;
            if (packet.type === "result") {
              clearTimeout(timer);
              resolve(JSON.parse(packet.response));
            } else if (packet.type === "error") {
              throw new Error(packet.message);
            }
          } catch (error) {
            clearTimeout(timer);
            reject(error);
          }
        };
        worker.postMessage(JSON.stringify(envelope));
      }));
    }
    return replies;
  } finally {
    worker.terminate();
  }
}

export function registerNativeParityCases({test, expect, ready}: Hooks) {
  const available = existsSync(fixturePath);
  const fixtures = available ? readFixtures() : [];
  // Keep each group below Playwright's individual test deadline on slower hosts.
  test.describe("production browser Worker matches all native wire fixtures", () => {
    test.skip(!available, "Run mise run web:test to generate native fixtures");
    for (let first = 0; first < Math.max(fixtures.length, 1); first += 10) {
      const group = fixtures.slice(first, first + 10);
      test(`native wire fixtures ${first} through ${first + group.length - 1}`, async ({page}) => {
        expect(fixtures.length, "native fixtures must be nonempty").toBeGreaterThan(0);
        expect(group.length, "each parity group must exercise fixtures").toBeGreaterThan(0);
        await ready(page);
        for (const [offset, fixture] of group.entries()) {
          const [actual] = await page.evaluate(runWorker, {requests: [fixture.request], fresh: true});
          expect(actual, `native/browser fixture ${first + offset}`).toEqual(fixture.expected);
        }
      });
    }
  });

  test("one Worker session preserves native parity across source changes and repeated queries", async ({page}) => {
    if (!available) throw new Error("Run mise run web:test to generate native fixtures");
    expect(fixtures.length, "native fixtures must be nonempty").toBeGreaterThan(0);
    await ready(page);
    const requests = fixtures.map(({request}) => request);
    const replies = await page.evaluate(runWorker, {requests, fresh: false});
    expect(replies).toEqual(fixtures.map(({expected}) => expected));
  });
}

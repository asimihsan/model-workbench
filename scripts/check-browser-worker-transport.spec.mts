import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFileSync} from "node:fs";
import playwright, {type Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import fixture from "../crates/protocol/tests/fixtures/worker-envelopes.json" with {type: "json"};
import type {WorkerRequest} from "@workbench/worker-request";
import type {WorkerResponse} from "@workbench/worker-response";

const {expect, test} = playwright;

declare global {
  var workerTransportProbe: string[];
}

function responseText(value: unknown): string {
  assert.ok(typeof value === "object" && value !== null &&
    "response" in value && typeof value.response === "string");
  return value.response;
}

function reportKind(text: string): unknown {
  const reply: unknown = JSON.parse(text);
  assert.ok(typeof reply === "object" && reply !== null && "report" in reply);
  assert.ok(typeof reply.report === "object" && reply.report !== null && "kind" in reply.report);
  return reply.report.kind;
}

const source = readFileSync(new URL("../examples/fair-lock/fair_lock.model", import.meta.url), "utf8");

async function isolatedWorkerPage(page: Page) {
  await page.route("**/worker-transport-test", route => route.fulfill({
    body: "<!DOCTYPE html><title>Workbench Worker transport</title>",
    contentType: "text/html",
    headers: {"Content-Security-Policy": "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; connect-src 'self'"},
  }));
  await page.goto("/worker-transport-test");
}

test("packaged Worker reports transport failures and recovers in the same session", {tag: "@worker-transport"}, async ({page}) => {
  await isolatedWorkerPage(page);
  const setup = fixture.requests.valid[0];
  assert.ok(setup);
  const request = setup satisfies WorkerRequest;
  const rows = await page.evaluate(async ({source, setup}) => {
    const worker = new Worker("/pkg/engine-worker.js", {type: "module"});
    const messages: unknown[] = [];
    let onMessage: ((message: unknown) => void) | undefined;
    let rejectMessage: ((error: Error) => void) | undefined;
    worker.onmessage = ({data}: MessageEvent<string>) => {
      const message: unknown = JSON.parse(data);
      if (onMessage) {
        const resolve = onMessage;
        onMessage = undefined;
        resolve(message);
      } else {
        messages.push(message);
      }
    };
    worker.onerror = event => rejectMessage?.(new Error(event.message));
    const next = (): Promise<unknown> => {
      if (messages.length) return Promise.resolve(messages.shift());
      return new Promise((resolve, reject) => { onMessage = resolve; rejectMessage = reject; });
    };
    const send = (request: WorkerRequest) => worker.postMessage(JSON.stringify(request));
    try {
      const ready = await next();
      worker.postMessage("not JSON");
      const malformed = await next();
      // @ts-expect-error A request must carry the original JSON text.
      send({...setup, request: 42});
      const wrongShape = await next();
      send({...setup, request: JSON.stringify({operation: "describe", source})});
      const started = await next();
      const description = await next();
      const group = {...setup, id: "shared", request: JSON.stringify({operation: "study_safety_batch",
        source, solver: "exhaustive", share_safety: true,
        filters: {scenarios: ["Weak"], properties: ["BothWaiting", "MutualExclusion"]}, work_limit: "10000"})};
      send(group);
      const sharedStarted = await next();
      const shared = await next();
      return {ready, malformed, wrongShape, started, description, sharedStarted, shared};
    } finally {
      worker.terminate();
    }
  }, {source, setup: request});
  const {id, revision} = request;
  expect(rows.ready).toEqual(fixture.responses.valid[0]);
  expect(rows.malformed).toEqual({type: "error", message: expect.any(String)});
  expect(rows.wrongShape).toEqual({type: "error", id, revision, message: "TypeError: Invalid Worker request envelope"});
  expect(rows.started).toEqual({type: "started", id, revision} satisfies WorkerResponse);
  expect(rows.description).toEqual({type: "result", id, revision, response: expect.any(String)});
  expect(reportKind(responseText(rows.description))).toBe("description");
  expect(rows.sharedStarted).toEqual({type: "started", id: "shared", revision} satisfies WorkerResponse);
  const sharedResponse = responseText(rows.shared);
  expect(rows.shared).toEqual({type: "result", id: "shared", revision, response: expect.any(String),
    presentation_sha256: createHash("sha256").update(sharedResponse).digest("hex")});
  expect(reportKind(sharedResponse)).toBe("study_safety_batch_v1");
});

test("an engine initialization failure is a Worker error without an identity", {tag: "@worker-transport"}, async ({page}) => {
  await page.route("**/pkg/engine_bg.wasm", route => route.abort());
  await isolatedWorkerPage(page);
  const message = await page.evaluate(() => new Promise((resolve, reject) => {
    const worker = new Worker("/pkg/engine-worker.js", {type: "module"});
    worker.onerror = event => { worker.terminate(); reject(new Error(event.message)); };
    worker.onmessage = ({data}) => { worker.terminate(); resolve(JSON.parse(data)); };
  }));
  expect(message).toEqual({type: "error", message: expect.stringMatching(/^WASM initialization failed:/)});
});


test("stale and duplicate Worker replies leave the current check intact", {tag: "@worker-transport"}, async ({page}) => {
  await page.addInitScript(() => {
    const send = Worker.prototype.postMessage;
    globalThis.workerTransportProbe = [];
    Worker.prototype.postMessage = function (this: Worker, message: unknown, ...options: unknown[]) {
      if (typeof message === "string") {
        const packet: unknown = JSON.parse(message);
        if (typeof packet !== "object" || packet === null ||
            !("id" in packet) || typeof packet.id !== "string" ||
            !("revision" in packet) || typeof packet.revision !== "string" ||
            !("request" in packet) || typeof packet.request !== "string") {
          return Reflect.apply(send, this, [message, ...options]);
        }
        const {id, revision, request} = packet;
        const parsed: unknown = JSON.parse(request);
        const operation = typeof parsed === "object" && parsed !== null && "operation" in parsed
          ? parsed.operation : undefined;
        if (operation === "check" || operation === "check_verified") {
          const deliver = (data: unknown, label: string) => {
            globalThis.workerTransportProbe.push(label);
            this.dispatchEvent(new MessageEvent("message", {data: JSON.stringify(data)}));
          };
          const fault = {type: "error", message: "Injected stale Worker error", id, revision} satisfies WorkerResponse;
          queueMicrotask(() => {
            deliver({type: "result", id: `${id}-retired`, revision: 9}, "malformed stale id");
            deliver({...fault, id: `${id}-retired`}, "wrong id");
            deliver({...fault, revision: `${revision}-retired`}, "stale revision");
          });
          const afterResult = ({data}: MessageEvent<string>) => {
            const reply: unknown = JSON.parse(data);
            if (typeof reply === "object" && reply !== null &&
                "type" in reply && reply.type === "result" &&
                "id" in reply && reply.id === id && "revision" in reply && reply.revision === revision) {
              this.removeEventListener("message", afterResult);
              queueMicrotask(() => deliver(fault, "duplicate terminal"));
            }
          };
          this.addEventListener("message", afterResult);
        }
      }
      return Reflect.apply(send, this, [message, ...options]);
    };
  });
  await page.goto("/?example=rollback");
  await page.locator("#scenario").selectOption("reorderable");
  await page.locator("#property").selectOption("ConvergedWhenQuiescent");
  await page.locator("#run").click();
  await expect.poll(() => page.evaluate(() => globalThis.workerTransportProbe)).toEqual([
    "malformed stale id", "wrong id", "stale revision", "duplicate terminal",
  ]);
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "violation");
  await expect(page.locator("#transport-status")).not.toContainText("Injected stale Worker error");
  await expect(page.locator("#run")).toBeEnabled();
});

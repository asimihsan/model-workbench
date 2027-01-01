import {createHash} from "node:crypto";
import {readFileSync} from "node:fs";
import {expect, test} from "../crates/web/bridge/node_modules/@playwright/test/index.mjs";

const fixture = JSON.parse(readFileSync(new URL(
  "../crates/protocol/tests/fixtures/worker-envelopes.json", import.meta.url), "utf8"));
const source = readFileSync(new URL("../examples/fair-lock/fair_lock.model", import.meta.url), "utf8");

async function isolatedWorkerPage(page) {
  await page.route("**/worker-transport-test", route => route.fulfill({
    body: "<!DOCTYPE html><title>Workbench Worker transport</title>",
    contentType: "text/html",
    headers: {"Content-Security-Policy": "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; connect-src 'self'"},
  }));
  await page.goto("/worker-transport-test");
}

test("packaged Worker reports transport failures and recovers in the same session", {tag: "@worker-transport"}, async ({page}) => {
  await isolatedWorkerPage(page);
  const rows = await page.evaluate(async ({source, setup}) => {
    const worker = new Worker("/pkg/engine-worker.js", {type: "module"});
    const messages = [];
    let onMessage;
    let rejectMessage;
    worker.onmessage = ({data}) => {
      const message = JSON.parse(data);
      if (onMessage) {
        const resolve = onMessage;
        onMessage = undefined;
        resolve(message);
      } else {
        messages.push(message);
      }
    };
    worker.onerror = event => rejectMessage?.(new Error(event.message));
    const next = () => {
      if (messages.length) return Promise.resolve(messages.shift());
      return new Promise((resolve, reject) => { onMessage = resolve; rejectMessage = reject; });
    };
    const send = request => worker.postMessage(JSON.stringify(request));
    try {
      const ready = await next();
      worker.postMessage("not JSON");
      const malformed = await next();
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
  }, {source, setup: fixture.requests.valid[0]});
  const {id, revision} = fixture.requests.valid[0];
  expect(rows.ready).toEqual(fixture.responses.valid[0]);
  expect(rows.malformed).toEqual({type: "error", message: expect.any(String)});
  expect(rows.wrongShape).toEqual({type: "error", id, revision, message: "TypeError: Invalid Worker request envelope"});
  expect(rows.started).toEqual({type: "started", id, revision});
  expect(rows.description).toEqual({type: "result", id, revision, response: expect.any(String)});
  expect(JSON.parse(rows.description.response).report.kind).toBe("description");
  expect(rows.sharedStarted).toEqual({type: "started", id: "shared", revision});
  expect(rows.shared).toEqual({type: "result", id: "shared", revision, response: expect.any(String),
    presentation_sha256: createHash("sha256").update(rows.shared.response).digest("hex")});
  expect(JSON.parse(rows.shared.response).report.kind).toBe("study_safety_batch_v1");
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
    Worker.prototype.postMessage = function (message, ...options) {
      if (typeof message === "string") {
        const packet = JSON.parse(message);
        const {operation} = JSON.parse(packet.request);
        if (operation === "check" || operation === "check_verified") {
          const deliver = (data, label) => {
            globalThis.workerTransportProbe.push(label);
            this.dispatchEvent(new MessageEvent("message", {data: JSON.stringify(data)}));
          };
          const fault = {type: "error", message: "Injected stale Worker error", id: packet.id,
            revision: packet.revision};
          queueMicrotask(() => {
            deliver({type: "result", id: `${packet.id}-retired`, revision: 9}, "malformed stale id");
            deliver({...fault, id: `${packet.id}-retired`}, "wrong id");
            deliver({...fault, revision: `${packet.revision}-retired`}, "stale revision");
          });
          const afterResult = ({data}) => {
            const reply = JSON.parse(data);
            if (reply.type === "result" && reply.id === packet.id && reply.revision === packet.revision) {
              this.removeEventListener("message", afterResult);
              queueMicrotask(() => deliver(fault, "duplicate terminal"));
            }
          };
          this.addEventListener("message", afterResult);
        }
      }
      return send.call(this, message, ...options);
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

import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import test from "node:test";
import {stagedModule} from "./staged-web-runtime.mjs";
import type {ToolRequest} from "@workbench/tool-registry";

// @ts-expect-error Node-only receipt tests must not have browser globals.
type BrowserGlobal = typeof document;

declare module "./staged-web-runtime.mjs" {
  export function stagedModule(name: "tool-evidence.js", options: {wire: true}): Promise<
    typeof import("@workbench/tool-evidence")
  >;
  export function stagedModule(name: "validate-shorten-loop-reply.mjs", options: {wire: true}): Promise<{
    default(value: unknown): boolean;
  }>;
}

const {readToolReceipt} = await stagedModule("tool-receipt.js");
const {receiptResult} = await stagedModule("tool-evidence.js", {wire: true});
const digest = (text: string) => createHash("sha256").update(text).digest("hex");
type Receipt = Awaited<ReturnType<typeof readToolReceipt>>;
type Diagnostic = Extract<Extract<Receipt, {kind: "result"}>["result"], {status: "diagnostic"}>;

const source = "model Queue {}";
const diagnostic = {
  status: "diagnostic",
  kind: "parse",
  message: "invalid declaration",
  span: {start: 1, end: 2},
  truncated: false,
  source_sha256: digest(source),
} satisfies Diagnostic;

test("receipt packets distinguish exact raw, diagnostic and output-limit shapes", async () => {
  const raw = ' {"ok":true,"report":{}}\n';
  const packet = {raw, presentation_sha256: digest(raw)};
  assert.deepEqual(await readToolReceipt(packet, source, raw.length), {kind: "raw", raw});
  assert.deepEqual(await readToolReceipt(diagnostic, source, 0), {kind: "result", result: diagnostic});
  const outputLimit = {status: "output_limit"};
  assert.deepEqual(await readToolReceipt(outputLimit, source, 0), {kind: "result", result: outputLimit});
  for (const bad of [
    {...packet, raw: raw.trim()}, {...packet, status: "output_limit"},
    {...packet, presentation_sha256: 7}, {...outputLimit, raw: ""},
    {...diagnostic, span: {start: 3, end: 2}}, {...diagnostic, truncated: "false"},
    {...diagnostic, message: "x".repeat(1025)}, {...diagnostic, kind: "é".repeat(65536)},
    {...diagnostic, source_sha256: digest(source + "\n")}, Object.create(packet), [raw, digest(raw)],
  ]) await assert.rejects(readToolReceipt(bad, source, raw.length));
  await assert.rejects(readToolReceipt(packet, source, raw.length - 1));
});

test("the receipt handler snapshots diagnostic data before loading its reader", async () => {
  const packet = structuredClone(diagnostic);
  const request = {operation: "replay_diagram", source, trace: "{}"} satisfies Extract<ToolRequest, {operation: "replay_diagram"}>;
  const result = receiptResult(packet, request);
  packet.message = "substituted";
  packet.span.start = 0;
  packet.source_sha256 = digest("other");
  assert.deepEqual(await result, diagnostic);
});

test("the byte limit includes UTF-8 expansion and the raw receipt digest", async () => {
  const raw = "é".repeat(32736);
  const packet = {raw, presentation_sha256: digest(raw)};
  assert.equal((await readToolReceipt(packet, source, 65472)).kind, "raw");
  const over = raw + "x";
  await assert.rejects(readToolReceipt({raw: over, presentation_sha256: digest(over)}, source, 65472));
  const request = {operation: "shorten_loop", source, trace: "{}", work_limit: "1"} satisfies Extract<ToolRequest, {operation: "shorten_loop"}>;
  const reply = JSON.stringify({ok:true, report:{
    kind:"loop_shortening_v1", source_sha256:digest(source), trace_sha256:digest(request.trace),
    work:"1", work_limit:"1", outcome:{status:"unchanged",original_steps:1},
  }});
  const atLimit = " ".repeat(65472 - reply.length) + reply;
  const exact = {raw:atLimit, presentation_sha256:digest(atLimit)};
  const mutable = {...request};
  const reading = receiptResult(exact, mutable);
  Object.assign(mutable, {operation: "check_recording", source: "other", trace: "other", work_limit: "0"});
  assert.equal((await reading).status, "unchanged");
  const {default: validate} = await stagedModule("validate-shorten-loop-reply.mjs", {wire: true});
  assert.equal(validate(JSON.parse(exact.raw)), true);
  assert.deepEqual(await readToolReceipt(exact, source, 65472), {kind: "raw", raw: exact.raw});
  await assert.rejects(
    receiptResult(exact, {...request, trace: "other"}),
    {message: "Shortening receipt changed in transit"},
  );
  const overLimit = atLimit + " ";
  await assert.rejects(receiptResult({raw:overLimit, presentation_sha256:digest(overLimit)}, request));
  assert.equal((await receiptResult({raw:overLimit, presentation_sha256:digest(overLimit)}, request, true)).status, "unchanged");

  const substituted = JSON.stringify({ok: true, report: {
    kind: "loop_shortening_v1", source_sha256: digest(source), trace_sha256: digest(request.trace),
    work: "1", work_limit: "1", outcome: {status: "unchanged"},
  }});
  await assert.rejects(receiptResult({raw:substituted, presentation_sha256:digest(substituted)}, request));
});

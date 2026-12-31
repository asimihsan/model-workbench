import assert from "node:assert/strict";
import { readSummary } from "./runtime/tool-summary.js";

export async function verifySummaryTypes(packet: unknown): Promise<void> {
  const result = await readSummary(packet, {operation: "describe"});
  assert.equal(typeof result.status, "string");
  // @ts-expect-error A status typo must fail type checking.
  void result.stauts;
}

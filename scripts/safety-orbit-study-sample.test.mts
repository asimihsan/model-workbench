import assert from "node:assert/strict";
import test from "node:test";
import { sampleStudy } from "./safety-orbit-study-sample.mts";
import type { ReplayReply } from "@workbench/replay-reply";

test("the safety study requires a boolean result before attempting replay", async () => {
  const input = { source: "", scenario: "Safe", property: "Consistent", participant: "RM", limit: 1, quotient: false };
  for (const ok of ["false", 1]) {
    const engine = {
      init: async () => ({ memory: new WebAssembly.Memory({ initial: 1 }) }),
      check_safety_study: () => JSON.stringify({ ok, trace: "{}" }),
      execute: () => assert.fail("must reject a malformed result before replay"),
    };
    await assert.rejects(sampleStudy(engine, (_reply): _reply is ReplayReply => false, input),
      /Invalid safety study result/);
  }
});

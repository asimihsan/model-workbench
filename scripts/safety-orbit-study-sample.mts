import { parseWireJson } from "../crates/web/bridge/contracts/parse-wire-json.mts";
import type { ReplayReply } from "@workbench/replay-reply";
import type { ReplayRequest } from "@workbench/replay-request";

export type StudyInput = {
  source: string;
  scenario: string;
  property: string;
  participant: string;
  limit: number;
  quotient: boolean;
};

// The feature-gated study has its own measurement format.
type StudyResult =
  | { ok: false; kind: string; message: string; trace?: never }
  | {
    ok: true;
    scenario: string;
    property: string;
    outcome: "Holds" | "Violation" | "Cutoff";
    coverage: string;
    work: string;
    states: string;
    named_edges: string;
    trace: string | null;
  };

export type StudyMeasurement =
  | { error: string }
  | { result: StudyResult; replay: ReplayReply | null; before: number; after: number; elapsed: number };

interface StudyEngine {
  init(): Promise<{ memory: WebAssembly.Memory }>;
  check_safety_study(source: string, scenario: string, property: string, participant: string,
    quotient: boolean, limit: number): string;
  execute(request: string): string;
}

export async function sampleStudy(
  { init, check_safety_study, execute }: StudyEngine,
  validateReplay: (reply: unknown) => reply is ReplayReply,
  { source, scenario, property, participant, quotient, limit }: StudyInput,
): Promise<StudyMeasurement> {
  const wasm = await init();
  const before = wasm.memory.buffer.byteLength;
  const start = performance.now();
  const result: StudyResult = JSON.parse(check_safety_study(source, scenario, property, participant, quotient, limit));
  const elapsed = performance.now() - start;
  const after = wasm.memory.buffer.byteLength;

  if (typeof result?.ok !== "boolean") throw new Error("Invalid safety study result");

  let replay = null;
  if (result.trace) {
    const request: Extract<ReplayRequest, { operation: "replay" }> = {
      operation: "replay", source, trace: result.trace, work_limit: String(limit),
    };
    const reply = parseWireJson(execute(JSON.stringify(request)));
    if (!validateReplay(reply)) throw new Error("Invalid study replay reply");
    replay = reply;
  }
  return { result, replay, before, after, elapsed };
}

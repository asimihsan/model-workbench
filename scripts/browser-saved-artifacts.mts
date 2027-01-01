// Read only the artifact fields used by independent browser assertions.
interface TracePayload extends Record<string, unknown> {
  witness: Record<string, unknown> & {steps: unknown[]};
}

export function tracePayload(text: string): TracePayload {
  const envelope: unknown = JSON.parse(text);
  if (!envelope || typeof envelope !== "object" || !("payload" in envelope)) throw Error("Missing trace payload");
  const {payload} = envelope;
  if (!payload || typeof payload !== "object" || !("witness" in payload)) throw Error("Missing trace witness");
  const {witness} = payload;
  if (!witness || typeof witness !== "object" || !("steps" in witness) || !Array.isArray(witness.steps)) {
    throw Error("Missing trace steps");
  }
  return {...payload,witness:{...witness,steps:witness.steps}};
}

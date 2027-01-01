interface DiagnosticSpan {
  start: number;
  end: number;
}

interface Diagnostic {
  status: "diagnostic";
  kind: string;
  message: string;
  span: DiagnosticSpan | null;
  truncated: boolean;
  source_sha256: string;
}

type ReceiptPacket =
  | {kind: "raw"; raw: string}
  | {kind: "result"; result: Diagnostic | {status: "output_limit"}};

const encoder = new TextEncoder();

async function digestBytes(input: Uint8Array<ArrayBuffer>): Promise<string> {
  const bytes = await crypto.subtle.digest("SHA-256", input);
  return Array.from(new Uint8Array(bytes), byte => byte.toString(16).padStart(2, "0")).join("");
}

export function digestText(text: string): Promise<string> {
  return digestBytes(encoder.encode(text));
}

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function diagnosticSpan(value: unknown): DiagnosticSpan | null {
  if (value === null) return null;
  if (record(value) && Object.keys(value).length === 2 &&
      Object.hasOwn(value, "start") && Object.hasOwn(value, "end")) {
    const {start, end} = value;
    if (typeof start === "number" && typeof end === "number" &&
        Number.isSafeInteger(start) && Number.isSafeInteger(end) && start >= 0 && start <= end) {
      return {start, end};
    }
  }
  throw Error("Invalid receipt diagnostic span");
}

/** Take a snapshot of the exact Worker packet before checking its digest. */
export async function readToolReceipt(
  packet: unknown,
  source: string,
  maxRawBytes: number,
): Promise<ReceiptPacket> {
  if (!record(packet)) throw Error("Invalid receipt packet");
  const fields = Object.keys(packet);
  if (fields.length === 2 && Object.hasOwn(packet, "raw") && Object.hasOwn(packet, "presentation_sha256")) {
    const {raw, presentation_sha256} = packet;
    if (typeof raw === "string" && raw.length !== 0 && raw.length <= maxRawBytes &&
        typeof presentation_sha256 === "string") {
      const bytes = encoder.encode(raw);
      if (bytes.length <= maxRawBytes && presentation_sha256 === await digestBytes(bytes)) {
        return {kind: "raw", raw};
      }
    }
  } else if (fields.length === 1 && Object.hasOwn(packet, "status") && packet["status"] === "output_limit") {
    return {kind: "result", result: {status: "output_limit"}};
  } else if (fields.length === 6 && ["status", "kind", "message", "span", "truncated", "source_sha256"]
      .every(field => Object.hasOwn(packet, field))) {
    const {status, kind, message, span, truncated, source_sha256} = packet;
    if (status === "diagnostic" && typeof kind === "string" && kind.length <= 65536 &&
        typeof message === "string" && message.length <= 1024 &&
        typeof truncated === "boolean" && typeof source_sha256 === "string" && source_sha256.length === 64) {
      const result = {status, kind, message, span: diagnosticSpan(span), truncated, source_sha256} as const;
      if (encoder.encode(JSON.stringify(result)).length <= 65536 && source_sha256 === await digestText(source)) {
        return {kind: "result", result};
      }
    }
  }
  throw Error("Invalid receipt packet");
}

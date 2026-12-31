// Summaries (including batches) have no single engine presentation digest.
// Bind the Worker's validated output to the exact normalized input. This
// detects drift between endpoints. It does not authenticate the Worker.
export interface Summary {
  status: string;
  [key: string]: unknown;
}

const encoder = new TextEncoder();

function isSummary(value: unknown): value is Summary {
  return typeof value === "object" && value !== null && !Array.isArray(value) &&
    "status" in value && Object.hasOwn(value, "status") && typeof value.status === "string";
}

async function fingerprint(request: unknown, text: string): Promise<string> {
  const bytes = encoder.encode(JSON.stringify(request)+"\n"+text);
  const hash = await crypto.subtle.digest("SHA-256",bytes);
  return Array.from(new Uint8Array(hash), byte=>byte.toString(16).padStart(2,"0")).join("");
}

export async function sealSummary(request: unknown, result: Summary): Promise<Summary> {
  const text = JSON.stringify(result);
  if (encoder.encode(text).length > 65536) return {status:"output_limit"};
  return {...result,summary_sha256:await fingerprint(request,text)};
}

export async function readSummary(packet: unknown, request: unknown): Promise<Summary> {
  if (!isSummary(packet)) throw Error("Invalid summary packet");
  const {summary_sha256,...result} = packet;
  if (result.status==="output_limit" && Object.keys(result).length===1) return {status:"output_limit"};
  // Capture the bytes before yielding. A later listener can still edit
  // nested objects on the message event while the digest is pending.
  const text = JSON.stringify(result);
  if (typeof summary_sha256 !== "string" || encoder.encode(text).length > 65536 ||
      summary_sha256 !== await fingerprint(request,text)) throw Error();
  const decoded: unknown = JSON.parse(text);
  if (!isSummary(decoded)) throw Error("Invalid summary payload");
  return decoded;
}

// Summaries (including batches) have no single engine presentation digest.
// Bind the Worker's validated output to the exact normalized input. This
// detects drift between endpoints. It does not authenticate the Worker.
const encoder = new TextEncoder();

async function fingerprint(request, text) {
  const bytes = encoder.encode(JSON.stringify(request)+"\n"+text);
  const hash = await crypto.subtle.digest("SHA-256",bytes);
  return Array.from(new Uint8Array(hash), byte=>byte.toString(16).padStart(2,"0")).join("");
}

export async function sealSummary(request,result) {
  const text = JSON.stringify(result);
  if (encoder.encode(text).length > 65536) return {status:"output_limit"};
  return {...result,summary_sha256:await fingerprint(request,text)};
}

export async function readSummary(packet,request) {
  const {summary_sha256,...result} = packet;
  if (result.status==="output_limit" && Object.keys(result).length===1) return {status:"output_limit"};
  // Capture the bytes before yielding. A later listener can still edit
  // nested objects on the message event while the digest is pending.
  const text = JSON.stringify(result);
  if (typeof summary_sha256 !== "string" || encoder.encode(text).length > 65536 ||
      summary_sha256 !== await fingerprint(request,text)) throw Error();
  return JSON.parse(text);
}

import type {WireOperationMap} from "./wire-operation-map.mjs";
import {bundlePresentation} from "./bundle-policy.mjs";
import {parseWireJson} from "./parse-wire-json.mjs";
import validRequest from "./validate-bundle-request.mjs";

interface Engine {
  execute(request: string): string;
  presentation_sha256(): string | undefined;
}

export async function bundleReply(engine: Engine, entry: string, bundleText: string,
  digest: (raw: string) => Promise<string>): Promise<{
    manifest: unknown;
    reply: WireOperationMap["resolve_bundle"]["reply"];
  } | undefined> {
  let manifest: unknown;
  try {
    manifest = JSON.parse(bundleText);
  } catch {
    return;
  }
  // Pass original JSON to the engine. A JS reserialization could silently
  // discard duplicate keys or change spelling before native admission.
  const raw = engine.execute(`{"operation":"resolve_bundle","entry":${JSON.stringify(entry)},"bundle":${bundleText}}`);
  const receipt = bundlePresentation ? engine.presentation_sha256() : undefined;
  const reply = parseWireJson(raw);
  const {default: validReply} = await import("./validate-bundle-reply.mjs");
  if (!validReply(reply)) throw Error("Invalid bundle reply");
  if (reply.ok) {
    if (!validRequest({operation:"resolve_bundle",entry,bundle:manifest})) throw Error("Invalid bundle request");
    if (bundlePresentation && receipt !== await digest(raw)) throw Error("Bundle reply changed in transit");
  }
  return {manifest,reply};
}

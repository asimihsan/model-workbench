import type {WireOperationMap} from "./wire-operation-map.mjs";
import {bundlePresentation} from "./bundle-policy.mjs";
import {parseWireJson} from "./parse-wire-json.mjs";
import validRequest from "./validate-bundle-request.mjs";

type BundleOperation = WireOperationMap["resolve_bundle"];
type Digest = (raw: string) => Promise<string>;

interface Engine {
  execute(request: string): string;
  presentation_sha256(): string | undefined;
}

export async function bundleReply(engine: Engine, entry: string, bundleText: string,
  digest: Digest): Promise<BundleOperation["reply"] | undefined> {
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
    const request = {operation:"resolve_bundle",entry,bundle:manifest};
    if (!validRequest(request)) throw Error("Invalid bundle request");
    if (bundlePresentation && receipt !== await digest(raw)) throw Error("Bundle reply changed in transit");
    if (!await bundleMatches(request,reply.report.source,digest)) throw Error("Bundle reply does not match the requested entry");
  }
  return reply;
}

// Recompute the v1 identity of the reachable sources. Native admission
// restricts IDs to ASCII, so sibling ordering agrees with Rust.
async function bundleMatches({entry,bundle}: BundleOperation["request"], source: string, digest: Digest): Promise<boolean> {
  if (bundle.sources.length > 32) return false;
  const parts = new Map(bundle.sources.map(part => [part.id,part]));
  if (parts.size !== bundle.sources.length) return false;
  const active = new Set<string>();
  const done = new Set<string>();
  const identity: [id: string, dependencies: string[], sourceHash: string][] = [];
  async function visit(id: string): Promise<boolean> {
    if (done.has(id)) return true;
    const part = parts.get(id);
    if (!part || active.has(id)) return false;
    active.add(id);
    const dependencies = [...part.requires].sort();
    for (const dep of dependencies) if (!await visit(dep)) return false;
    identity.push([id,dependencies,await digest(part.source)]);
    active.delete(id);
    done.add(id);
    return true;
  }
  if (!await visit(entry)) return false;
  const key = await digest(JSON.stringify([entry,identity]));
  return source.startsWith("// model-workbench bundle v1 "+key+"\n");
}

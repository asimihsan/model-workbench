export const record = value => value !== null && typeof value === "object" && !Array.isArray(value);
export const paid = (work, limit) => typeof work === "string" && /^(0|[1-9][0-9]*)$/.test(work) &&
  BigInt(work) <= BigInt(limit);
export const selectionMatches = (selection, expected) =>
  record(selection?.scope) && typeof selection.model === "string" &&
  selection.scenario === expected.scenario && selection.property === expected.property;

export function tracePayload(trace) {
  // Serde accepts positional finite envelopes and payloads as well as records.
  const envelope = JSON.parse(trace);
  const raw = Array.isArray(envelope) ? envelope[2] : envelope.payload;
  const payload = Array.isArray(raw) ?
    {source_sha256:raw[0],model:raw[1],scenario:raw[2],property:raw[3],bindings:raw[4],witness:raw[5]} : raw;
  if (Array.isArray(payload.witness)) payload.witness = {initial:payload.witness[0],steps:payload.witness[1]};
  return payload;
}

export function sameJson(left, right) {
  if (left === right) return true;
  if (Array.isArray(left)) return Array.isArray(right) && left.length === right.length &&
    left.every((item,index) => sameJson(item,right[index]));
  return record(left) && record(right) && Object.keys(left).length === Object.keys(right).length &&
    Object.keys(left).every(key => Object.hasOwn(right,key) && sameJson(left[key],right[key]));
}

/** @param {unknown} value @returns {value is Record<string, unknown>} */
export const record = value => value !== null && typeof value === "object" && !Array.isArray(value);

/** @param {unknown} work @param {string | number | bigint | boolean} limit */
export const paid = (work, limit) => typeof work === "string" && /^(0|[1-9][0-9]*)$/.test(work) &&
  BigInt(work) <= BigInt(limit);

/** @param {unknown} selection @param {{scenario?: unknown, property?: unknown}} expected */
export const selectionMatches = (selection, expected) =>
  record(selection) && record(selection["scope"]) && typeof selection["model"] === "string" &&
  selection["scenario"] === expected.scenario && selection["property"] === expected.property;

/** @param {string} trace */
export function tracePayload(trace) {
  // Serde accepts positional finite envelopes and payloads as well as records.
  /** @type {unknown} */
  const envelope = JSON.parse(trace);
  /** @type {unknown} */
  const raw = Array.isArray(envelope) ? envelope[2] : record(envelope) ? envelope["payload"] : undefined;
  /** @type {readonly unknown[] | undefined} */
  const parts = Array.isArray(raw) ? raw : undefined;
  const payload = parts ?
    {source_sha256:parts[0],model:parts[1],scenario:parts[2],property:parts[3],bindings:parts[4],witness:parts[5]} : raw;
  if (!record(payload)) throw Error("Invalid trace payload");
  const witness = payload["witness"];
  if (Array.isArray(witness)) {
    /** @type {readonly unknown[]} */
    const parts = witness;
    payload["witness"] = {initial:parts[0],steps:parts[1]};
  }
  return payload;
}

/** @param {unknown} left @param {unknown} right @returns {boolean} */
export function sameJson(left, right) {
  if (left === right) return true;
  if (Array.isArray(left)) return Array.isArray(right) && left.length === right.length &&
    left.every((item,index) => sameJson(item,right[index]));
  return record(left) && record(right) && Object.keys(left).length === Object.keys(right).length &&
    Object.keys(left).every(key => Object.hasOwn(right,key) && sameJson(left[key],right[key]));
}

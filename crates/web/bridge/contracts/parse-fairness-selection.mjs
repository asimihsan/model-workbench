import validate from "./validate.mjs";

/** @typedef {import("./selection.js").FairnessSelection} FairnessSelection */
/** @typedef {"fairness.ordinal.range" | "fairness.ordinal.type" |
 * "fairness.work_limit.decimal" | "fairness.work_limit.type" |
 * "fairness.work_limit.required" | "fairness.selection.unknown_field" |
 * "fairness.selection.shape"} Rule */
/** @typedef {{stage: "shape", rule: Rule, pointer: string}} ShapeIssue */
/** @typedef {{ok: true, value: FairnessSelection} | {ok: false, issues: [ShapeIssue]}} ParseResult */

/** @param {unknown} value @param {string} name */
function hasNonJsonField(value, name) {
  if (typeof value !== "object" || value === null || !(name in value)) return false;
  const field = Object.getOwnPropertyDescriptor(value, name);
  return !field?.enumerable || !Object.hasOwn(field, "value") || field.value === undefined;
}

/** @param {NonNullable<typeof validate.errors>[number] | undefined} error @returns {ShapeIssue} */
function issueFor(error) {
  if (error?.instancePath === "/evidence_row") {
    if (error.keyword === "maximum" || error.keyword === "minimum") {
      return {stage: "shape", rule: "fairness.ordinal.range", pointer: "/evidence_row"};
    }
    if (error.keyword === "type") {
      return {stage: "shape", rule: "fairness.ordinal.type", pointer: "/evidence_row"};
    }
  }
  if (error?.instancePath === "/work_limit") {
    if (error.keyword === "pattern") {
      return {stage: "shape", rule: "fairness.work_limit.decimal", pointer: "/work_limit"};
    }
    if (error.keyword === "type") {
      return {stage: "shape", rule: "fairness.work_limit.type", pointer: "/work_limit"};
    }
  }
  if (error?.keyword === "required" && error.params["missingProperty"] === "work_limit") {
    return {stage: "shape", rule: "fairness.work_limit.required", pointer: "/work_limit"};
  }
  if (error?.keyword === "additionalProperties") {
    const field = error.params["additionalProperty"];
    // Point at the containing object when the supplied key would make the issue too large.
    const pointer = typeof field === "string" && field.length <= 64
      ? "/" + field.replaceAll("~", "~0").replaceAll("/", "~1") : "";
    return {stage: "shape", rule: "fairness.selection.unknown_field", pointer};
  }
  return {stage: "shape", rule: "fairness.selection.shape", pointer: ""};
}

/** Validate a decoded JSON value and copy a single issue before another validation can run.
 * @param {unknown} value
 * @returns {ParseResult}
 */
export function parseFairnessSelection(value) {
  if (isFairnessSelection(value)) return {ok: true, value};
  if (hasNonJsonField(value, "evidence_row")) {
    return {ok: false, issues: [{stage: "shape", rule: "fairness.ordinal.type", pointer: "/evidence_row"}]};
  }
  if (hasNonJsonField(value, "work_limit")) {
    return {ok: false, issues: [{stage: "shape", rule: "fairness.work_limit.type", pointer: "/work_limit"}]};
  }
  return {ok: false, issues: [issueFor(validate.errors?.[0])]};
}

/** Test the shape of a decoded JSON value without constructing a parse result.
 * @param {unknown} value
 * @returns {value is FairnessSelection}
 */
export function isFairnessSelection(value) {
  return !hasNonJsonField(value, "evidence_row") && !hasNonJsonField(value, "work_limit") && validate(value);
}

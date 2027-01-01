import type {DescribeRequest} from "./describe-request.mjs";
import {describeFlags, describeInputSchema} from "./describe-registration.mjs";
import validate from "./validate-describe-tool.mjs";

export {describeInputSchema};

const maxSourceLength = describeInputSchema.properties.source.maxLength;
const bytes = new TextEncoder();

export function describeRequest(value: unknown): DescribeRequest | undefined {
  if (!value || typeof value !== "object" || Array.isArray(value) ||
      Object.keys(value).some(key => !Object.hasOwn(describeInputSchema.properties,key))) return;
  const args = value as Record<string, unknown>;
  const source = Object.hasOwn(args,"source") ? args["source"] : undefined;
  // Reject over-budget input before Ajv or TextEncoder scans the string.
  if (typeof source !== "string" || source.length > maxSourceLength) return;
  const snapshot: Record<string, unknown> = {source};
  for (const flag of describeFlags) {
    if (!Object.hasOwn(args,flag)) continue;
    const selected = args[flag];
    if (typeof selected !== "boolean") return;
    snapshot[flag] = selected;
  }
  if (!validate(snapshot) || source.trim() === "" || /[\uD800-\uDFFF]/u.test(source) ||
      bytes.encode(source).length > maxSourceLength) return;
  return {operation: "describe", ...snapshot, include_variables: true};
}

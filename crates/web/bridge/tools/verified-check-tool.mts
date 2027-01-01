import type {CheckRequest} from "./check-request.mjs";
import {verifiedCheckInputSchema, verifiedTextLimits} from "./verified-check-registration.mjs";
import validate from "./validate-verified-check-tool.mjs";

export {verifiedCheckInputSchema};

const bytes = new TextEncoder();

function validText(value: unknown, max: number): boolean {
  return typeof value === "string" && value.length <= max && value.trim() !== "" &&
    !/[\uD800-\uDFFF]/u.test(value) && bytes.encode(value).length <= max;
}

export function verifiedCheckRequest(value: unknown): Extract<CheckRequest, {operation:"check_verified"}> | undefined {
  if (!value || typeof value !== "object" || Array.isArray(value) ||
      Object.keys(value).some(key => !Object.hasOwn(verifiedCheckInputSchema.properties, key))) return;
  const args = value as Record<string, unknown>;
  const snapshot: Record<string, unknown> = Object.create(null);
  for (const key of Object.keys(verifiedCheckInputSchema.properties)) {
    if (Object.hasOwn(args, key)) snapshot[key] = args[key];
  }
  if (!validate(snapshot) || Object.entries(verifiedTextLimits).some(([key, max]) =>
    Object.hasOwn(snapshot, key) && !validText(snapshot[key], max))) return;

  const {source, scenario, property, solver, work_limit, instance} = snapshot;
  return {
    operation: "check_verified", source, scenario, property, solver,
    options: {work_limit},
    ...(instance === undefined ? {} : {instance}),
  };
}

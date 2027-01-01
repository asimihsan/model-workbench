import type {CheckRequest} from "./check-request.mjs";
import {inputSchema as verifiedCheckInputSchema, textLimits} from "./verified-check-registration.mjs";
import {ownFields, validTextFields} from "./tool-input.mjs";
import validate from "./validate-verified-check-tool.mjs";

export {verifiedCheckInputSchema};

export function verifiedCheckRequest(value: unknown): Extract<CheckRequest, {operation:"check_verified"}> | undefined {
  const snapshot = ownFields(value, verifiedCheckInputSchema.properties);
  if (!snapshot || !validate(snapshot) || !validTextFields(snapshot, textLimits)) return;

  const {source, scenario, property, solver, work_limit, instance} = snapshot;
  return {
    operation: "check_verified", source, scenario, property, solver,
    options: {work_limit},
    ...(instance === undefined ? {} : {instance}),
  };
}

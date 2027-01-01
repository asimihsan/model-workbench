import type {CheckRequest} from "./check-request.mjs";
import {inputSchema as ordinaryCheckInputSchema, textLimits} from "./ordinary-check-registration.mjs";
import {ownFields, ownTextList, validTextFields} from "./tool-input.mjs";
import validate from "./validate-ordinary-check-tool.mjs";

export {ordinaryCheckInputSchema};

const keyList = ordinaryCheckInputSchema.properties.canonical_keys;

export function ordinaryCheckRequest(value: unknown): Extract<CheckRequest, {operation:"check"}> | undefined {
  const snapshot = ownFields(value, ordinaryCheckInputSchema.properties);
  if (!snapshot) return;

  if (Object.hasOwn(snapshot,"canonical_keys")) {
    const keys = ownTextList(snapshot["canonical_keys"],keyList);
    if (!keys) return;
    snapshot["canonical_keys"] = keys;
  }
  if (!validate(snapshot) || !validTextFields(snapshot,textLimits)) return;

  const {source, scenario, property, work_limit, canonical_keys, include_trace, include_instance,
    generation = "auto", execution = "auto"} = snapshot;
  return {
    operation: "check", source, scenario, property,
    options: {
      work_limit, generation, execution,
      ...(canonical_keys === undefined ? {} : {symmetry:{keys:canonical_keys}}),
    },
    ...(include_trace === undefined ? {} : {include_trace}),
    ...(include_instance === undefined ? {} : {include_instance}),
  };
}

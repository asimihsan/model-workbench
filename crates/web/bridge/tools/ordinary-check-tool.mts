import type {CheckRequest} from "./check-request.mjs";
import {inputSchema as ordinaryCheckInputSchema, textLimits} from "./ordinary-check-registration.mjs";
import {ownFields, validText, validTextFields} from "./tool-input.mjs";
import validate from "./validate-ordinary-check-tool.mjs";

export {ordinaryCheckInputSchema};

const keyList = ordinaryCheckInputSchema.properties.canonical_keys;

export function ordinaryCheckRequest(value: unknown): Extract<CheckRequest, {operation:"check"}> | undefined {
  const snapshot = ownFields(value, ordinaryCheckInputSchema.properties);
  if (!snapshot) return;

  if (Object.hasOwn(snapshot,"canonical_keys")) {
    const keys = snapshot.canonical_keys;
    if (!Array.isArray(keys)) return;
    const count = keys.length;
    if (count < keyList.minItems || count > keyList.maxItems) return;
    snapshot.canonical_keys = Array.from({length:count}, (_, index) =>
      Object.hasOwn(keys,index) ? keys[index] : undefined);
  }
  if (!validate(snapshot) || !validTextFields(snapshot,textLimits)) return;

  const {source, scenario, property, work_limit, canonical_keys, include_trace, include_instance,
    generation = "auto", execution = "auto"} = snapshot;
  if (canonical_keys?.some(key => !validText(key,keyList.items.maxLength))) return;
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

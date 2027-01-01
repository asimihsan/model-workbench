import type {ContrastRequest} from "./contrast-request.mjs";
import {inputSchema as contrastInputSchema, textLimits} from "./contrast-registration.mjs";
import {ownFields, ownTextList, validTextFields} from "./tool-input.mjs";
import validate from "./validate-contrast-tool.mjs";

export {contrastInputSchema};

export function contrastRequest(value: unknown): ContrastRequest | undefined {
  const fields = contrastInputSchema.properties;
  const input = ownFields(value,fields);
  if (!input) return;
  if (Object.hasOwn(input,"observables")) {
    if (input["mode"] !== "behavior") return;
    const names = ownTextList(input["observables"],fields.observables);
    if (!names) return;
    input["observables"] = names;
  }
  if (!validate(input) || !validTextFields(input,textLimits)) return;
  return {operation:"contrast", ...input};
}

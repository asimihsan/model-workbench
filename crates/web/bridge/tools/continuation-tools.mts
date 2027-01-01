import type {ContinuationRequest} from "./continuation-request.mjs";
import {inputSchema as continuationChoicesInputSchema, textLimits as choicesLimits} from "./continuation-choices-registration.mjs";
import {inputSchema as continuationCheckInputSchema, textLimits as checkLimits} from "./continuation-check-registration.mjs";
import {ownFields, validTextFields} from "./tool-input.mjs";
import isChoices from "./validate-continuation-choices-tool.mjs";
import isCheck from "./validate-continuation-check-tool.mjs";
import isContinuation from "./validate-continuation-request-tool.mjs";

export {continuationChoicesInputSchema, continuationCheckInputSchema};

export function continuationChoicesRequest(value: unknown): ContinuationRequest | undefined {
  const input = ownFields(value,continuationChoicesInputSchema.properties);
  if (!input || !isChoices(input) || !validTextFields(input,choicesLimits)) return;
  const {limit,...branch} = input;
  return {...branch,operation:"continuation",command:{kind:"choices",limit}};
}

export function continuationCheckRequest(value: unknown): ContinuationRequest | undefined {
  const input = ownFields(value,continuationCheckInputSchema.properties);
  if (!input || !isCheck(input) || !validTextFields(input,checkLimits)) return;
  const {selected,...branch} = input;
  try {
    const step: unknown = JSON.parse(selected, (_key, value: unknown) => {
      if (typeof value === "string" && /[\uD800-\uDFFF]/u.test(value)) {
        throw Error("Selected step contains an unpaired surrogate");
      }
      return value;
    });
    // Preserve the caller's exact step spelling. This also detects duplicate
    // keys and numeric normalization before checking the typed bindings.
    if (JSON.stringify(step) !== selected) return;
    const request = {...branch,operation:"continuation",command:{kind:"check",selected:step}};
    if (isContinuation(request)) return request;
  } catch {
    return;
  }
}

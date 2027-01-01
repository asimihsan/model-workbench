import type {ObservationRequest} from "./observation-request.mjs";
import {inputSchema as inspectPropertyInputSchema, textLimits as inspectLimits} from "./inspect-property-registration.mjs";
import {inputSchema as invariantCoverageInputSchema, textLimits as invariantLimits} from "./invariant-coverage-registration.mjs";
import {inputSchema as pendingCoverageInputSchema, textLimits as pendingLimits} from "./pending-coverage-registration.mjs";
import {ownFields, validTextFields} from "./tool-input.mjs";
import validateInspect from "./validate-inspect-property-tool.mjs";
import validateInvariant from "./validate-invariant-coverage-tool.mjs";
import validatePending from "./validate-pending-coverage-tool.mjs";

export {inspectPropertyInputSchema, invariantCoverageInputSchema, pendingCoverageInputSchema};

const tools = {
  inspect_property: {fields:inspectPropertyInputSchema.properties,limits:inspectLimits,validate:validateInspect},
  invariant_coverage: {fields:invariantCoverageInputSchema.properties,limits:invariantLimits,validate:validateInvariant},
  pending_coverage: {fields:pendingCoverageInputSchema.properties,limits:pendingLimits,validate:validatePending},
} satisfies Record<ObservationRequest["operation"], unknown>;

export function observationRequest(operation: ObservationRequest["operation"], value: unknown):
  ObservationRequest | undefined {
  const {fields,limits,validate} = tools[operation];
  const input = ownFields(value,fields);
  if (!input || !validate(input) || !validTextFields(input,limits)) return;
  return {operation,...input};
}

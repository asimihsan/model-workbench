import type {ResolveBundleToolArguments} from "./resolve-bundle-tool-arguments.mjs";
import {inputSchema as bundleInputSchema, textLimits} from "./resolve-bundle-registration.mjs";
import {ownFields, validTextFields} from "./tool-input.mjs";
import validate from "./validate-resolve-bundle-tool.mjs";

export {bundleInputSchema};

type BundleToolRequest = ResolveBundleToolArguments & {operation: "resolve_bundle"};

export function bundleRequest(value: unknown): BundleToolRequest | undefined {
  const input = ownFields(value, bundleInputSchema.properties);
  if (!input || !validate(input) || !validTextFields(input, textLimits)) return;
  return {operation: "resolve_bundle", ...input};
}

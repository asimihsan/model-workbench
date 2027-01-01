import type {CheckAllToolArguments} from "./check-all-tool-arguments.mjs";
import type {CompareScenariosToolArguments} from "./compare-scenarios-tool-arguments.mjs";
import {inputSchema as checkAllInputSchema, textLimits as allLimits} from "./check-all-registration.mjs";
import {inputSchema as compareScenariosInputSchema, textLimits as compareLimits} from "./compare-scenarios-registration.mjs";
import {ownFields, ownTextList, validTextFields} from "./tool-input.mjs";
import isCheckAll from "./validate-check-all-tool.mjs";
import isCompare from "./validate-compare-scenarios-tool.mjs";

export {checkAllInputSchema, compareScenariosInputSchema};

export function checkAllRequest(value: unknown): ({operation:"check_all"} & CheckAllToolArguments) | undefined {
  const fields = checkAllInputSchema.properties;
  const input = ownFields(value,fields);
  if (!input) return;
  for (const key of ["scenarios","properties"] as const) {
    if (!Object.hasOwn(input,key)) continue;
    const names = ownTextList(input[key],fields[key]);
    if (!names) return;
    input[key] = names;
  }
  if (!isCheckAll(input) || !validTextFields(input,allLimits)) return;
  return {operation:"check_all", ...input};
}

export function compareScenariosRequest(value: unknown): ({operation:"compare_scenarios"} & CompareScenariosToolArguments) | undefined {
  const fields = compareScenariosInputSchema.properties;
  const input = ownFields(value,fields);
  if (!input) return;
  const scenarios = ownTextList(input["scenarios"],fields.scenarios);
  if (!scenarios) return;
  input["scenarios"] = scenarios;
  if (!isCompare(input) || !validTextFields(input,compareLimits)) return;
  return {operation:"compare_scenarios", ...input};
}

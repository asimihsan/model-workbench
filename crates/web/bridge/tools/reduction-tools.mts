import type {ReductionRequest} from "./reduction-request.mjs";
import {inputSchema as inspectReductionInputSchema, textLimits as inspectLimits} from "./inspect-reduction-registration.mjs";
import {inputSchema as checkReducedSafetyInputSchema, textLimits as checkLimits} from "./check-reduced-safety-registration.mjs";
import {maxSwaps as inspectMaxSwaps} from "./inspect-reduction-policy.mjs";
import {maxSwaps as checkMaxSwaps} from "./check-reduced-safety-policy.mjs";
import {ownFields, ownTextList, validText, validTextFields} from "./tool-input.mjs";
import isInspect from "./validate-inspect-reduction-tool.mjs";
import isCheck from "./validate-check-reduced-safety-tool.mjs";

export {inspectReductionInputSchema, checkReducedSafetyInputSchema};

export function inspectReductionRequest(value: unknown): ReductionRequest | undefined {
  const input = reductionInput(value,inspectReductionInputSchema.properties,inspectLimits,inspectMaxSwaps);
  if (!input || !isInspect(input)) return;
  const {source,classes = [],...selection} = input;
  return {operation:"inspect_reduction",source,request:{...selection,classes}};
}

export function checkReducedSafetyRequest(value: unknown): ReductionRequest | undefined {
  const input = reductionInput(value,checkReducedSafetyInputSchema.properties,checkLimits,checkMaxSwaps);
  if (!input || !isCheck(input)) return;
  const {source,classes = [],...selection} = input;
  return {operation:"check_reduced_safety",source,request:{...selection,classes}};
}

type Bounds = typeof inspectReductionInputSchema.properties;

function reductionInput(value: unknown, fields: Bounds, limits: Record<string,number>,
  maxSwaps: number): Record<string,unknown> | undefined {
  const input = ownFields(value,fields);
  if (!input || !validTextFields(input,limits)) return;
  if (Object.hasOwn(input,"classes")) {
    const classes = ownedClasses(input["classes"],fields.classes,maxSwaps);
    if (!classes) return;
    input["classes"] = classes;
  }
  return input;
}

function ownedClasses(value: unknown, bounds: Bounds["classes"], maxSwaps: number) {
  if (!Array.isArray(value)) return;
  const length = value.length;
  if (!Number.isSafeInteger(length) || length < bounds.minItems || length > bounds.maxItems) return;
  const properties = bounds.items.properties;
  const classes: {sort:string; members:string[]}[] = [];
  const sorts = new Set<string>();
  let swaps = 0;
  for (let index = 0; index < length; index++) {
    const group = ownFields(Object.hasOwn(value,index) ? value[index] : undefined,properties);
    if (!group) return;
    const {sort} = group;
    if (typeof sort !== "string" || !validText(sort,properties.sort.maxLength) || sorts.has(sort)) return;
    const members = ownTextList(group["members"],properties.members);
    if (!members) return;
    swaps += members.length - 1;
    if (swaps > maxSwaps) return;
    sorts.add(sort);
    classes.push({sort,members});
  }
  return classes;
}

import type {FairnessRequest} from "./fairness-request.mjs";
import {inputSchema as compareFairnessInputSchema, textLimits as compareLimits} from "./compare-fairness-registration.mjs";
import {inputSchema as inspectFairnessInputSchema, textLimits as inspectLimits} from "./inspect-fairness-registration.mjs";
import {inputSchema as relaxFairnessInputSchema, textLimits as relaxLimits} from "./relax-fairness-registration.mjs";
import {ownFields, ownTextList, validTextFields} from "./tool-input.mjs";
import isCompare from "./validate-compare-fairness-tool.mjs";
import isInspect from "./validate-inspect-fairness-tool.mjs";
import isRelax from "./validate-relax-fairness-tool.mjs";

export {compareFairnessInputSchema, inspectFairnessInputSchema, relaxFairnessInputSchema};

export function inspectFairnessRequest(value: unknown): FairnessRequest | undefined {
  const input = ownFields(value,inspectFairnessInputSchema.properties);
  if (!input || !isInspect(input) || !validTextFields(input,inspectLimits)) return;
  return {operation:"inspect_fairness", ...input};
}

export function relaxFairnessRequest(value: unknown): FairnessRequest | undefined {
  const input = ownFields(value,relaxFairnessInputSchema.properties);
  if (!input || !isRelax(input) || !validTextFields(input,relaxLimits)) return;
  return {operation:"relax_fairness", ...input};
}

export function compareFairnessRequest(value: unknown): FairnessRequest | undefined {
  const fields = compareFairnessInputSchema.properties;
  const input = ownFields(value,fields);
  if (!input) return;
  const scenarios = ownTextList(input["scenarios"],fields.scenarios);
  if (!scenarios) return;
  input["scenarios"] = scenarios;
  if (Object.hasOwn(input,"coordinates")) {
    const coordinates = ownCoordinates(input["coordinates"],scenarios);
    if (!coordinates) return;
    input["coordinates"] = coordinates;
  }
  if (!isCompare(input) || !validTextFields(input,compareLimits)) return;
  const coordinates = input.coordinates;
  if (coordinates && fields.coordinates.uniqueItems &&
      new Set(coordinates.map(point => point.join(","))).size !== coordinates.length) return;
  return {operation:"compare_fairness", ...input};
}

function ownCoordinates(value: unknown, scenarios: string[]): number[][] | undefined {
  if (!Array.isArray(value) || value.length !== scenarios.length ||
      new Set(scenarios).size !== scenarios.length) return;
  const maxAxes = compareFairnessInputSchema.properties.coordinates.items.maxItems;
  const points: number[][] = [];
  for (let index = 0; index < scenarios.length; index++) {
    const point: unknown = Object.hasOwn(value,index) ? value[index] : undefined;
    if (!Array.isArray(point)) return;
    const count = point.length;
    if (!Number.isSafeInteger(count) || count < 0 || count > maxAxes) return;
    if (points[0] && count !== points[0].length) return;
    const axes: number[] = [];
    for (let axis = 0; axis < count; axis++) {
      const coordinate: unknown = Object.hasOwn(point,axis) ? point[axis] : undefined;
      if (typeof coordinate !== "number") return;
      axes.push(coordinate);
    }
    points.push(axes);
  }
  // Validate byte bounds after snapshotting, before checking tuple identities.
  return points;
}

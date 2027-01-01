import type {ReplayRequest} from "./replay-request.mjs";
import {inputSchema as replayInputSchema, textLimits as replayLimits} from "./replay-registration.mjs";
import {inputSchema as replayDiagramInputSchema, textLimits as diagramLimits} from "./replay-diagram-registration.mjs";
import {inputSchema as shortenLoopInputSchema, textLimits as shortenLimits} from "./shorten-loop-registration.mjs";
import {ownFields, validTextFields} from "./tool-input.mjs";
import isReplay from "./validate-replay-tool.mjs";
import isDiagram from "./validate-replay-diagram-tool.mjs";
import isShorten from "./validate-shorten-loop-tool.mjs";

export {replayInputSchema, replayDiagramInputSchema, shortenLoopInputSchema};

export function replayRequest(value: unknown): Extract<ReplayRequest,{operation:"replay"}> | undefined {
  const input = ownFields(value,replayInputSchema.properties);
  if (!input || !isReplay(input) || !validTextFields(input,replayLimits)) return;
  const {source,trace,work_limit,explain_fairness,guard_work_limit} = input;
  if (guard_work_limit !== undefined && explain_fairness !== true) return;
  return {
    operation:"replay", source, trace, work_limit,
    ...(explain_fairness === undefined ? {} : {explain_fairness}),
    ...(guard_work_limit === undefined ? {} : {guard_work_limit}),
  };
}

export function replayDiagramRequest(value: unknown): Extract<ReplayRequest,{operation:"replay_diagram"}> | undefined {
  const input = ownFields(value,replayDiagramInputSchema.properties);
  if (!input || !isDiagram(input) || !validTextFields(input,diagramLimits)) return;
  const {source,trace,work_limit,detail} = input;
  return {
    operation:"replay_diagram", source, trace, work_limit,
    ...(detail === undefined ? {} : {detail}),
  };
}

export function shortenLoopRequest(value: unknown): Extract<ReplayRequest,{operation:"shorten_loop"}> | undefined {
  const input = ownFields(value,shortenLoopInputSchema.properties);
  if (!input || !isShorten(input) || !validTextFields(input,shortenLimits)) return;
  return {operation:"shorten_loop", source:input.source, trace:input.trace, work_limit:input.work_limit};
}

import type {Summary} from "./tool-summary.js";

export interface ToolInputSchema {
  type: string;
  properties: object;
  required: string[];
  additionalProperties: boolean;
}

export interface ModelContext {
  registerTool(tool: {
    name: string;
    description: string;
    inputSchema: ToolInputSchema;
    annotations: {readOnlyHint: true; untrustedContentHint: true};
    execute(args: unknown, options?: {signal?: AbortSignal}): Promise<Summary>;
  }, options: {signal: AbortSignal}): void | Promise<void>;
  waitForToolsUntil?(registration: Promise<void>): void;
}

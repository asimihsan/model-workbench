import type {ToolRequest} from "./tool-registry.mjs";
import type {Summary} from "./tool-summary.js";

interface EvidenceRequest {
  operation: string;
  include_trace?: boolean;
  include_instance?: boolean;
}

export function usesReceipt(request: EvidenceRequest): boolean;
export function receiptResult(packet: unknown, request: ToolRequest, local?: boolean): Promise<Summary>;

import {sameJson} from "./tool-evidence-checks.js";
import {diagramPresentationMatches} from "./tool-replay-evidence.js";
import {ordinaryInstanceMatches, ordinaryTraceMatches} from "./tool-ordinary-attachments.js";
import {ordinarySummary} from "./tool-ordinary-summary.js";

export {recordingMatches} from "./tool-recording-evidence.js";
export {continuationMatches} from "./tool-continuation-evidence.js";
export {fairnessInspectionMatches} from "./tool-fairness-evidence.js";
export {contrastMatches} from "./tool-contrast.js";
export {diagramMatches, lessonWitnessMatches, replayMatches} from "./tool-replay-evidence.js";
export {ordinaryTraceMatches} from "./tool-ordinary-attachments.js";
export {generationMatches, ordinarySummary} from "./tool-ordinary-summary.js";

// Verify the final Worker hop before exposing a replacement artifact.
// The digest detects transport drift. The engine performs strict replay.
export function shorteningResult(packet, request, local = false) {
  return receiptResult(packet,{...request,operation:"shorten_loop"},local);
}

// Internal envelope, two artifact digests and the presentation digest
// add up to 261 bytes. The exported answer retains its own 64 KiB cap.
export const ordinaryPacketLimit = 65536 + 320;

// The worker and its caller must agree on which successful replies carry
// the original response bytes instead of a summarized tool result.
export function usesReceipt({operation,include_trace,include_instance}) {
  if (operation === "check") return include_trace === true || include_instance === true;
  return ["invariant_coverage","pending_coverage","replay_diagram","shorten_loop","compare_fairness","relax_fairness","inspect_reduction",
    "check_reduced_safety","check_recording"].includes(operation);
}

export async function receiptResult(packet, request, local = false) {
  // Preserve the packet and its diagnostic span before lazy loading the reader.
  const snapshot = packet && typeof packet === "object" && !Array.isArray(packet)
    ? {...packet}
    : packet;
  if (snapshot !== packet && snapshot.span && typeof snapshot.span === "object" && !Array.isArray(snapshot.span)) {
    snapshot.span = {...snapshot.span};
  }
  const source = request.source;
  const operation = request.operation;
  const rawInput = ["check_recording", "shorten_loop", "replay_diagram", "invariant_coverage", "pending_coverage", "relax_fairness"].includes(operation)
    ? {...request}
    : undefined;
  const nestedInput = ["check", "compare_fairness", "inspect_reduction", "check_reduced_safety"].includes(operation)
    ? structuredClone(request)
    : undefined;
  const packetLimit = operation === "check" ? ordinaryPacketLimit : 65536;
  const limit = local && operation === "shorten_loop" ? 67108864 : packetLimit - 64;
  const {digestText: digest, readToolReceipt} = await import("./tool-receipt.js");
  const receipt = await readToolReceipt(snapshot, source, limit);
  if (receipt.kind === "result") return receipt.result;
  const {raw} = receipt;
  if (operation === "check_recording") {
    const {recordingReceipt} = await import("./recording-transport.js");
    return recordingReceipt(raw, rawInput, digest);
  }
  if (operation === "shorten_loop") {
    const {shorteningReceipt} = await import("./replay-transport.js");
    return shorteningReceipt(raw, rawInput, digest, local);
  }
  if (operation === "replay_diagram") {
    const {diagramReceipt} = await import("./replay-transport.js");
    return diagramReceipt(raw,rawInput,digest,diagramPresentationMatches);
  }
  if (operation === "invariant_coverage" || operation === "pending_coverage") {
    const {coverageReceipt} = await import("./observation-transport.js");
    return coverageReceipt(raw, rawInput, digest);
  }
  if (operation === "compare_fairness") {
    const {comparisonReceipt} = await import("./fairness-transport.js");
    return comparisonReceipt(raw, nestedInput, digest);
  }
  if (operation === "relax_fairness") {
    const {relaxationReceipt} = await import("./fairness-transport.js");
    return relaxationReceipt(raw, rawInput, digest, sameJson);
  }
  if (operation === "inspect_reduction" || operation === "check_reduced_safety") {
    const {reductionReceipt} = await import("./reduction-transport.js");
    // Reuse the visible report's Rust reader without mounting another UI.
    return reductionReceipt(raw, nestedInput, digest, sameJson, async evidence => {
      if (!await globalThis.WorkbenchUiReady) return false;
      const ui = await import("./pkg/ui.js");
      return ui.valid_reduced_receipt(evidence);
    });
  }
  if (operation === "check") {
    const {ordinaryAttachmentReceipt} = await import("./check-transport.js");
    return ordinaryAttachmentReceipt(raw,nestedInput,digest,{
      summarize: ordinarySummary,
      traceMatches: ordinaryTraceMatches,
      instanceMatches: (report,sourceHash,digest) => ordinaryInstanceMatches(report,sourceHash,digest,async artifact => {
        if (!await globalThis.WorkbenchUiReady) return false;
        const ui = await import("./pkg/ui.js");
        return ui.valid_configuration_receipt(artifact);
      }),
    });
  }
  throw Error("Unregistered receipt operation");
}

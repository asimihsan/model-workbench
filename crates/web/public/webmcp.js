import {describeInputSchema, describeRequest} from "./describe-tool.js";
import {verifiedCheckInputSchema, verifiedCheckRequest} from "./verified-check-tool.js";
import {ordinaryCheckInputSchema, ordinaryCheckRequest} from "./ordinary-check-tool.js";
import {replayInputSchema, replayRequest, replayDiagramInputSchema, replayDiagramRequest,
  shortenLoopInputSchema, shortenLoopRequest} from "./replay-tools.js";
import {checkAllInputSchema, checkAllRequest, compareScenariosInputSchema, compareScenariosRequest} from "./batch-tools.js";
import {contrastInputSchema, contrastRequest} from "./contrast-tool.js";
import {compareFairnessInputSchema, compareFairnessRequest, inspectFairnessInputSchema, inspectFairnessRequest,
  relaxFairnessInputSchema, relaxFairnessRequest} from "./fairness-tools.js";
import {continuationChoicesInputSchema, continuationChoicesRequest,
  continuationCheckInputSchema, continuationCheckRequest} from "./continuation-tools.js";
import {inspectReductionInputSchema, inspectReductionRequest,
  checkReducedSafetyInputSchema, checkReducedSafetyRequest} from "./reduction-tools.js";
import {inspectPropertyInputSchema, invariantCoverageInputSchema, pendingCoverageInputSchema,
  observationRequest} from "./observation-tools.js";
import {checkRecordingInputSchema, checkRecordingRequest, recordingResponseInputSchema, recordingResponseRequest,
  recordingContinuationInputSchema, recordingContinuationRequest} from "./recording-tools.js";
import {readSummary} from "./tool-summary.js";
import {receiptResult, usesReceipt} from "./tool-evidence.js";
// The caller supplies a complete model. No tool receives editor or application state.
const bytes = new TextEncoder();
const validText = (value, max) => typeof value === "string" && value.length <= max &&
  value.trim() !== "" && !/[\uD800-\uDFFF]/u.test(value) && bytes.encode(value).length <= max;
const fields = {
  describe: describeInputSchema.properties,
  check: ordinaryCheckInputSchema.properties,
  contrast: contrastInputSchema.properties,
  replay: replayInputSchema.properties,
  replay_diagram: replayDiagramInputSchema.properties,
  invariant_coverage:invariantCoverageInputSchema.properties,
  pending_coverage:pendingCoverageInputSchema.properties,
  check_verified: verifiedCheckInputSchema.properties,
  continuation_choices:continuationChoicesInputSchema.properties,
  continuation_check:continuationCheckInputSchema.properties,
  inspect_fairness:inspectFairnessInputSchema.properties,
  inspect_reduction:inspectReductionInputSchema.properties,
  check_reduced_safety:checkReducedSafetyInputSchema.properties,
  inspect_property:inspectPropertyInputSchema.properties,
  recording_response:recordingResponseInputSchema.properties,
  recording_continuation:recordingContinuationInputSchema.properties,
  check_recording:checkRecordingInputSchema.properties,
  compare_scenarios: compareScenariosInputSchema.properties,
  check_all: checkAllInputSchema.properties,
  shorten_loop: shortenLoopInputSchema.properties,
  relax_fairness:relaxFairnessInputSchema.properties,
  compare_fairness:compareFairnessInputSchema.properties,
  resolve_bundle:{
    entry:{type:"string",maxLength:64,pattern:"^[A-Za-z0-9_-]+$",description:"ID of the model to resolve."},
    bundle:{type:"string",minLength:1,maxLength:2097152,description:"Exact model-workbench/source-bundle/v1 JSON text, up to 2 MiB."}
  }
};
const descriptions = {
  relax_fairness:"Test each labeled scheduling assumption independently against the same baseline. Weaken strong rules and drop each rule. Inspection has a separate 5000000 work allowance. Checks and strict replay share work_limit. Compared may include violations. Inspect report.relaxation for replay status and trace digests. For evidence_row use report.selected_evidence.artifact. Replay a pair with its source and trace. Retry without evidence_row on output_limit. No combinations are tested.",
  compare_fairness:"Compare one temporal property across ordered scenarios sharing a scope and configuration. The shared allowance pays for checks first, then replay. Inspect report.comparison.summary for separate comparison and evidence completion. Compared can include violations. The first listed hold does not establish minimality. Check trigger coverage.",
  inspect_fairness:"List the weak and strong fairness obligations of one declared temporal query. Include a pinned instance if constants are free. Groups show the declaring scenario, source byte span and obligation indices. Inspection checks no executions and gives no progress verdict.",
  compare_scenarios:"Check one property independently in 2 to 32 distinct scenarios in the supplied order. First is baseline. Each row has the check_verified result and changes listing scope and binding names relative to baseline, or null if unavailable. Compare report.result.selection for values. A missing binding is free. No causal claim. Checked includes violations. Cutoffs or diagnostics mean incomplete. At most 5000000 requested work across all rows. Use contrast to investigate a specific path.",
  check_all:"Run 1 to 32 declared checks in source order, optionally intersecting scenarios and properties lists. Every name must match. Review selection.missing_combinations for undeclared pairs. Use the same solver and a work_limit per query. At most 5000000 total requested work. Prefer auto. Inspect each row's status and report.result.verdict. Checked includes violations. Incomplete means a per-check diagnostic or cutoff occurred. Declaration errors return diagnostic without rows. Replay individual traces separately.",
  check_recording:"Compare recorded commands, replies and observed fields with one supplied model and mapping. Matched explains this run only. Mismatch identifies the first incompatible prefix. Unresolved is inconclusive. Pass JSON.stringify(report) from a match to recording_response.",
  recording_response:"Replay one matched model path and observe a response property. Null responded_at means pending at the end of the observed prefix. A cutoff leaves gaps. This does not validate the recording mapping or prove eventual progress.",
  recording_continuation:"Explore fair futures of one modeled response trigger. Replay report.outcome.trace for fair_failure. This says nothing about unrecorded implementation behavior. A cutoff is inconclusive.",
  check_reduced_safety:"Check an invariant by certified reduction. Returns holds, violation or cutoff. Counts are representatives and generated named edges. Replay report.trace unchanged when present. Optional classes and analysis cap follow inspect_reduction.",
  inspect_reduction:"Plan reduced safety checking without visiting states. Ready means eligible, never a verdict. Inspect report.decision for retained and omitted variables, a decline reason, or a cutoff phase. Optionally supply a dependency analysis cap within work_limit and one class per enum sort, at most 16 adjacent swaps total.",
  inspect_property:"Inspect possible typed reads and upstream action dependencies. For behavioral state and action checks inspect report.influence. Static dependencies do not prove reachability or causality. Unknown or cutoff leaves gaps.",
  resolve_bundle:"Resolve a model from an explicit source bundle. No paths or URLs are fetched. Pass report.source unchanged to check_verified and replay. Resolution alone establishes no verdict.",
  continuation_choices:"Replay a temporal failure prefix and list concrete next steps. Supply report.trace and report.instance_artifact from check_verified. Truncated and cutoff lists do not establish absence. Choices alone cannot establish fairness.",
  continuation_check:"Check one exact next step after a temporal failure prefix. Inspect report.outcome for this obligation only. Replay report.failure_trace for fair_failure. A cutoff is inconclusive.",
  describe:"List state variables and declared scenario and property pairs for a supplied finite model. Does not check the design or validate all expressions.",
  check:"Check one supplied model and exact declared pair with ordinary exhaustive checking. A cutoff is inconclusive. Set include_trace to pass trace unchanged to replay or replay_diagram. Set include_instance to pin the selected configuration. Retry without artifacts on output_limit.",
  contrast:"Compare two scenarios for one property. Supply baseline_trace to replay a specific failure instead of searching for one. Optional state selects a baseline position. Use observables in behavior mode to track variable differences before a blocked call. Inspect assessment for the baseline path and alternative.result for the independent verdict. Blocking one path does not establish safety. Includes replayable trace text when available.",
  shorten_loop:"Remove exact copies of a repeated temporal loop under a shared work limit. Only shortened returns a replacement trace, after independent strict replay. Unchanged does not establish global minimality. Cutoff names the interrupted phase.",
  replay:"Strictly replay a trace against its original model. A valid replay confirms this execution only. Use explain_fairness with an optional separate guard_work_limit to diagnose disabling steps. Incomplete diagnoses do not change replay validity.",
  replay_diagram:"Strictly replay a supplied trace and return Mermaid sequence diagram text. A diagram describes this execution only. Keep the original trace for replay.",
  check_verified:"Check one supplied scenario and property with explicit solver selection. Prefer auto. Inspect report.result.verdict, solver and evidence. A cutoff is inconclusive. Optionally supply an instance to restrict the claim to one configuration. Replay report.trace separately.",
  pending_coverage:"For a single temporal response clause, count named edges and those taken while a response was due. Pending and discharging counts are per obligation. Only exhaustive reports establish absence. This does not establish fairness.",
  invariant_coverage:"Check a state invariant and measure branch and action activity in one labeled search. A passing implication can be unexercised. Only exhaustive observations establish absence. A cutoff leaves the check unresolved."
};

const generatedInputSchemas = Object.assign(Object.create(null), {
  check_recording:checkRecordingInputSchema, recording_response:recordingResponseInputSchema,
  recording_continuation:recordingContinuationInputSchema,
  inspect_property:inspectPropertyInputSchema, invariant_coverage:invariantCoverageInputSchema,
  pending_coverage:pendingCoverageInputSchema,
  inspect_reduction:inspectReductionInputSchema, check_reduced_safety:checkReducedSafetyInputSchema,
  continuation_choices:continuationChoicesInputSchema, continuation_check:continuationCheckInputSchema,
  compare_fairness:compareFairnessInputSchema, inspect_fairness:inspectFairnessInputSchema,
  relax_fairness:relaxFairnessInputSchema,
  describe: describeInputSchema,
  check: ordinaryCheckInputSchema,
  contrast: contrastInputSchema,
  check_verified: verifiedCheckInputSchema,
  replay: replayInputSchema,
  replay_diagram: replayDiagramInputSchema,
  shorten_loop: shortenLoopInputSchema,
  check_all: checkAllInputSchema,
  compare_scenarios: compareScenariosInputSchema,
});

export const toolNames = Object.freeze(Object.keys(fields).map(name=>"model_workbench_"+name));

function request(operation, args) {
  if (operation === "describe") return describeRequest(args);
  if (operation === "check") return ordinaryCheckRequest(args);
  if (operation === "contrast") return contrastRequest(args);
  if (operation === "check_verified") return verifiedCheckRequest(args);
  if (operation === "replay") return replayRequest(args);
  if (operation === "replay_diagram") return replayDiagramRequest(args);
  if (operation === "shorten_loop") return shortenLoopRequest(args);
  if (operation === "check_all") return checkAllRequest(args);
  if (operation === "compare_scenarios") return compareScenariosRequest(args);
  if (operation === "inspect_fairness") return inspectFairnessRequest(args);
  if (operation === "relax_fairness") return relaxFairnessRequest(args);
  if (operation === "compare_fairness") return compareFairnessRequest(args);
  if (operation === "continuation_choices") return continuationChoicesRequest(args);
  if (operation === "continuation_check") return continuationCheckRequest(args);
  if (operation === "inspect_reduction") return inspectReductionRequest(args);
  if (operation === "check_reduced_safety") return checkReducedSafetyRequest(args);
  if (operation === "inspect_property" || operation === "invariant_coverage" || operation === "pending_coverage") {
    return observationRequest(operation,args);
  }
  if (operation === "check_recording") return checkRecordingRequest(args);
  if (operation === "recording_response") return recordingResponseRequest(args);
  if (operation === "recording_continuation") return recordingContinuationRequest(args);
  if (operation === "resolve_bundle") {
    const fieldsForBundle = fields.resolve_bundle;
    if (!args || typeof args !== "object" || Array.isArray(args) ||
        Object.keys(args).some(key => !Object.hasOwn(fieldsForBundle,key)) ||
        !Object.hasOwn(args,"entry") || !Object.hasOwn(args,"bundle")) return;
    const {entry,bundle} = args;
    if (!validText(entry,fieldsForBundle.entry.maxLength) || /[^A-Za-z0-9_-]/.test(entry) ||
        !validText(bundle,fieldsForBundle.bundle.maxLength)) return;
    return {operation,entry,bundle};
  }
}

let cancel;
function run(input, signal) {
  if (!input) return {status:"invalid_input"};
  if (signal?.aborted) return {status:"cancelled"};
  if (cancel) return {status:"busy"};
  return new Promise(resolve => {
    let worker;
    const finish = result => {
      if (cancel !== abort) return;
      clearTimeout(timer);
      signal?.removeEventListener("abort", abort);
      cancel = undefined;
      worker?.terminate();
      resolve(result);
    };
    const abort = () => finish({status:"cancelled"});
    cancel = abort;
    const timer = setTimeout(() => finish({status:"timeout"}), 30000);
    signal?.addEventListener("abort", abort, {once:true});
    const failed = () => finish({status:"execution_error"});
    try {
      worker = new Worker(new URL("./tool-worker.js", import.meta.url), {type:"module"});
      worker.onerror = worker.onmessageerror = failed;
      worker.onmessage = event => {
        const read = usesReceipt(input) ? receiptResult : readSummary;
        read(event.data,input).then(finish,failed);
      };
      // Keep our question independent of adapters that edit the outgoing
      // message in place, including nested limits and selected bindings.
      worker.postMessage(structuredClone(input));
    } catch { failed(); }
  });
}

// First-party lessons can run the same explicit operations without WebMCP.
export function executeTool(operation, args, signal) {
  if (!Object.hasOwn(fields,operation)) return {status:"invalid_input"};
  return run(request(operation,args),signal);
}

export function install(context) {
  let registration;
  function start() {
    registration?.abort();
    registration = new AbortController();
    return register(context, registration);
  }
  window.addEventListener("pagehide", () => registration.abort());
  window.addEventListener("pageshow", event => {
    if (event.persisted) {
      const restored = start();
      context.waitForToolsUntil?.(restored);
    }
  });
  return start();
}

async function register(context, controller) {
  let ready = false;
  try {
    for (const [operation,properties] of Object.entries(fields)) {
      if (controller.signal.aborted) return;
      await context.registerTool({
        name:"model_workbench_" + operation,
        description:descriptions[operation],
        inputSchema:generatedInputSchemas[operation] ??
          {type:"object",properties,required:Object.keys(properties),additionalProperties:false},
        annotations:{readOnlyHint:true,untrustedContentHint:true},
        async execute(args, options) {
          if (!ready || controller.signal.aborted) return {status:"unavailable"};
          const signal = options?.signal
            ? AbortSignal.any([controller.signal, options.signal])
            : controller.signal;
          return executeTool(operation,args,signal);
        }
      },{signal:controller.signal});
    }
    ready = true;
  } catch {
    controller.abort();
    console.warn("Model Workbench browser tools unavailable.");
  }
}

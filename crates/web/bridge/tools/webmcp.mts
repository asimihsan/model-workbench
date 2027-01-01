import {describeInputSchema, describeRequest} from "./describe-tool.mjs";
import {verifiedCheckInputSchema, verifiedCheckRequest} from "./verified-check-tool.mjs";
import {ordinaryCheckInputSchema, ordinaryCheckRequest} from "./ordinary-check-tool.mjs";
import {replayInputSchema, replayRequest, replayDiagramInputSchema, replayDiagramRequest,
  shortenLoopInputSchema, shortenLoopRequest} from "./replay-tools.mjs";
import {checkAllInputSchema, checkAllRequest, compareScenariosInputSchema, compareScenariosRequest} from "./batch-tools.mjs";
import {contrastInputSchema, contrastRequest} from "./contrast-tool.mjs";
import {compareFairnessInputSchema, compareFairnessRequest, inspectFairnessInputSchema, inspectFairnessRequest,
  relaxFairnessInputSchema, relaxFairnessRequest} from "./fairness-tools.mjs";
import {continuationChoicesInputSchema, continuationChoicesRequest,
  continuationCheckInputSchema, continuationCheckRequest} from "./continuation-tools.mjs";
import {inspectReductionInputSchema, inspectReductionRequest,
  checkReducedSafetyInputSchema, checkReducedSafetyRequest} from "./reduction-tools.mjs";
import {inspectPropertyInputSchema, invariantCoverageInputSchema, pendingCoverageInputSchema,
  observationRequest} from "./observation-tools.mjs";
import {checkRecordingInputSchema, checkRecordingRequest, recordingResponseInputSchema, recordingResponseRequest,
  recordingContinuationInputSchema, recordingContinuationRequest} from "./recording-tools.mjs";
import {bundleInputSchema, bundleRequest} from "./bundle-tool.mjs";
import {readSummary, type Summary} from "./tool-summary.js";
import {receiptResult, usesReceipt} from "./tool-evidence.js";

// The caller supplies a complete model. No tool receives editor or application state.
interface ToolDescriptor {
  description: string;
  inputSchema: {
    type: string;
    properties: object;
    required: string[];
    additionalProperties: boolean;
  };
  request(value: unknown): {operation: string} | undefined;
}

const tools = {
  describe: {
    inputSchema: describeInputSchema,
    request: describeRequest,
    description: "List state variables and declared scenario and property pairs for a supplied finite model. Does not check the design or validate all expressions.",
  },
  check: {
    inputSchema: ordinaryCheckInputSchema,
    request: ordinaryCheckRequest,
    description: "Check one supplied model and exact declared pair with ordinary exhaustive checking. A cutoff is inconclusive. Set include_trace to pass trace unchanged to replay or replay_diagram. Set include_instance to pin the selected configuration. Retry without artifacts on output_limit.",
  },
  contrast: {
    inputSchema: contrastInputSchema,
    request: contrastRequest,
    description: "Compare two scenarios for one property. Supply baseline_trace to replay a specific failure instead of searching for one. Optional state selects a baseline position. Use observables in behavior mode to track variable differences before a blocked call. Inspect assessment for the baseline path and alternative.result for the independent verdict. Blocking one path does not establish safety. Includes replayable trace text when available.",
  },
  replay: {
    inputSchema: replayInputSchema,
    request: replayRequest,
    description: "Strictly replay a trace against its original model. A valid replay confirms this execution only. Use explain_fairness with an optional separate guard_work_limit to diagnose disabling steps. Incomplete diagnoses do not change replay validity.",
  },
  replay_diagram: {
    inputSchema: replayDiagramInputSchema,
    request: replayDiagramRequest,
    description: "Strictly replay a supplied trace and return Mermaid sequence diagram text. A diagram describes this execution only. Keep the original trace for replay.",
  },
  invariant_coverage: {
    inputSchema: invariantCoverageInputSchema,
    request: args => observationRequest("invariant_coverage", args),
    description: "Check a state invariant and measure branch and action activity in one labeled search. A passing implication can be unexercised. Only exhaustive observations establish absence. A cutoff leaves the check unresolved.",
  },
  pending_coverage: {
    inputSchema: pendingCoverageInputSchema,
    request: args => observationRequest("pending_coverage", args),
    description: "For a single temporal response clause, count named edges and those taken while a response was due. Pending and discharging counts are per obligation. Only exhaustive reports establish absence. This does not establish fairness.",
  },
  check_verified: {
    inputSchema: verifiedCheckInputSchema,
    request: verifiedCheckRequest,
    description: "Check one supplied scenario and property with explicit solver selection. Prefer auto. Inspect report.result.verdict, solver and evidence. A cutoff is inconclusive. Optionally supply an instance to restrict the claim to one configuration. Replay report.trace separately.",
  },
  continuation_choices: {
    inputSchema: continuationChoicesInputSchema,
    request: continuationChoicesRequest,
    description: "Replay a temporal failure prefix and list concrete next steps. Supply report.trace and report.instance_artifact from check_verified. Truncated and cutoff lists do not establish absence. Choices alone cannot establish fairness.",
  },
  continuation_check: {
    inputSchema: continuationCheckInputSchema,
    request: continuationCheckRequest,
    description: "Check one exact next step after a temporal failure prefix. Inspect report.outcome for this obligation only. Replay report.failure_trace for fair_failure. A cutoff is inconclusive.",
  },
  inspect_fairness: {
    inputSchema: inspectFairnessInputSchema,
    request: inspectFairnessRequest,
    description: "List the weak and strong fairness obligations of one declared temporal query. Include a pinned instance if constants are free. Groups show the declaring scenario, source byte span and obligation indices. Inspection checks no executions and gives no progress verdict.",
  },
  inspect_reduction: {
    inputSchema: inspectReductionInputSchema,
    request: inspectReductionRequest,
    description: "Plan reduced safety checking without visiting states. Ready means eligible, never a verdict. Inspect report.decision for retained and omitted variables, a decline reason, or a cutoff phase. Optionally supply a dependency analysis cap within work_limit and one class per enum sort, at most 16 adjacent swaps total.",
  },
  check_reduced_safety: {
    inputSchema: checkReducedSafetyInputSchema,
    request: checkReducedSafetyRequest,
    description: "Check an invariant by certified reduction. Returns holds, violation or cutoff. Counts are representatives and generated named edges. Replay report.trace unchanged when present. Optional classes and analysis cap follow inspect_reduction.",
  },
  inspect_property: {
    inputSchema: inspectPropertyInputSchema,
    request: args => observationRequest("inspect_property", args),
    description: "Inspect possible typed reads and upstream action dependencies. For behavioral state and action checks inspect report.influence. Static dependencies do not prove reachability or causality. Unknown or cutoff leaves gaps.",
  },
  recording_response: {
    inputSchema: recordingResponseInputSchema,
    request: recordingResponseRequest,
    description: "Replay one matched model path and observe a response property. Null responded_at means pending at the end of the observed prefix. A cutoff leaves gaps. This does not validate the recording mapping or prove eventual progress.",
  },
  recording_continuation: {
    inputSchema: recordingContinuationInputSchema,
    request: recordingContinuationRequest,
    description: "Explore fair futures of one modeled response trigger. Replay report.outcome.trace for fair_failure. This says nothing about unrecorded implementation behavior. A cutoff is inconclusive.",
  },
  check_recording: {
    inputSchema: checkRecordingInputSchema,
    request: checkRecordingRequest,
    description: "Compare recorded commands, replies and observed fields with one supplied model and mapping. Matched explains this run only. Mismatch identifies the first incompatible prefix. Unresolved is inconclusive. Pass JSON.stringify(report) from a match to recording_response.",
  },
  compare_scenarios: {
    inputSchema: compareScenariosInputSchema,
    request: compareScenariosRequest,
    description: "Check one property independently in 2 to 32 distinct scenarios in the supplied order. First is baseline. Each row has the check_verified result and changes listing scope and binding names relative to baseline, or null if unavailable. Compare report.result.selection for values. A missing binding is free. No causal claim. Checked includes violations. Cutoffs or diagnostics mean incomplete. At most 5000000 requested work across all rows. Use contrast to investigate a specific path.",
  },
  check_all: {
    inputSchema: checkAllInputSchema,
    request: checkAllRequest,
    description: "Run 1 to 32 declared checks in source order, optionally intersecting scenarios and properties lists. Every name must match. Review selection.missing_combinations for undeclared pairs. Use the same solver and a work_limit per query. At most 5000000 total requested work. Prefer auto. Inspect each row's status and report.result.verdict. Checked includes violations. Incomplete means a per-check diagnostic or cutoff occurred. Declaration errors return diagnostic without rows. Replay individual traces separately.",
  },
  shorten_loop: {
    inputSchema: shortenLoopInputSchema,
    request: shortenLoopRequest,
    description: "Remove exact copies of a repeated temporal loop under a shared work limit. Only shortened returns a replacement trace, after independent strict replay. Unchanged does not establish global minimality. Cutoff names the interrupted phase.",
  },
  relax_fairness: {
    inputSchema: relaxFairnessInputSchema,
    request: relaxFairnessRequest,
    description: "Test each labeled scheduling assumption independently against the same baseline. Weaken strong rules and drop each rule. Inspection has a separate 5000000 work allowance. Checks and strict replay share work_limit. Compared may include violations. Inspect report.relaxation for replay status and trace digests. For evidence_row use report.selected_evidence.artifact. Replay a pair with its source and trace. Retry without evidence_row on output_limit. No combinations are tested.",
  },
  compare_fairness: {
    inputSchema: compareFairnessInputSchema,
    request: compareFairnessRequest,
    description: "Compare one temporal property across ordered scenarios sharing a scope and configuration. The shared allowance pays for checks first, then replay. Inspect report.comparison.summary for separate comparison and evidence completion. Compared can include violations. The first listed hold does not establish minimality. Check trigger coverage.",
  },
  resolve_bundle: {
    inputSchema: bundleInputSchema,
    request: bundleRequest,
    description: "Resolve a model from an explicit source bundle. No paths or URLs are fetched. Pass report.source unchanged to check_verified and replay. Resolution alone establishes no verdict.",
  },
} satisfies Record<string, ToolDescriptor>;

type ToolOperation = keyof typeof tools;
export type ToolRequest = NonNullable<ReturnType<(typeof tools)[ToolOperation]["request"]>>;

interface ToolOptions {
  signal?: AbortSignal;
}

interface ModelContext {
  registerTool(tool: {
    name: string;
    description: string;
    inputSchema: ToolDescriptor["inputSchema"];
    annotations: {readOnlyHint: true; untrustedContentHint: true};
    execute(args: unknown, options?: ToolOptions): Promise<Summary>;
  }, options: {signal: AbortSignal}): void | Promise<void>;
  waitForToolsUntil?(registration: Promise<void>): void;
}

function isToolOperation(operation: unknown): operation is ToolOperation {
  return typeof operation === "string" && Object.hasOwn(tools, operation);
}

export const toolNames = Object.freeze(Object.keys(tools).map(name => "model_workbench_" + name));

let cancel: (() => void) | undefined;

function run(input: ToolRequest | undefined, signal?: AbortSignal): Summary | Promise<Summary> {
  if (!input) return {status:"invalid_input"};
  if (signal?.aborted) return {status:"cancelled"};
  if (cancel) return {status:"busy"};
  return new Promise(resolve => {
    let worker: Worker | undefined;
    const finish = (result: Summary) => {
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
      worker.onmessage = (event: MessageEvent<unknown>) => {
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
export function executeTool(operation: unknown, args: unknown, signal?: AbortSignal): Summary | Promise<Summary> {
  if (!isToolOperation(operation)) return {status:"invalid_input"};
  return run(tools[operation].request(args), signal);
}

export function install(context: ModelContext): Promise<void> {
  let registration: AbortController | undefined;
  function start() {
    registration?.abort();
    registration = new AbortController();
    return register(context, registration);
  }
  window.addEventListener("pagehide", () => registration?.abort());
  window.addEventListener("pageshow", event => {
    if (event.persisted) {
      const restored = start();
      context.waitForToolsUntil?.(restored);
    }
  });
  return start();
}

async function register(context: ModelContext, controller: AbortController): Promise<void> {
  let ready = false;
  try {
    for (const [operation, {inputSchema, description}] of Object.entries(tools)) {
      if (controller.signal.aborted) return;
      await context.registerTool({
        name:"model_workbench_" + operation,
        description,
        inputSchema,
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

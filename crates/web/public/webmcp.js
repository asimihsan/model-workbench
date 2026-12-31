import {readSummary} from "./tool-summary.js";
import {receiptResult, usesReceipt} from "./tool-evidence.js";
// The caller supplies a complete model. No tool receives editor or application state.
const bytes = new TextEncoder();
const validText = (value, max) => typeof value === "string" && value.length <= max &&
  value.trim() !== "" && !/[\uD800-\uDFFF]/u.test(value) && bytes.encode(value).length <= max;
const source = {type:"string", minLength:1, maxLength:262144, description:"Complete UTF-8 model, up to 262144 bytes."};
const name = {type:"string", minLength:1, maxLength:65536};
const workLimitCap = "5000000";
const workLimitPattern = boundedDecimal(workLimitCap);
const work_limit = {type:"string", pattern:workLimitPattern.source, description:`Decimal work allowance from 0 through ${workLimitCap}.`};

function boundedDecimal(maximum) {
  const alternatives = ["0", `[1-9][0-9]{0,${maximum.length-2}}`];
  for (let i = 0; i < maximum.length; i++) {
    const first = i === 0 ? 1 : 0;
    const last = Number(maximum[i]) - 1;
    if (last < first) continue;
    alternatives.push(`${maximum.slice(0,i)}[${first}-${last}][0-9]{${maximum.length-i-1}}`);
  }
  return new RegExp(`^(?:${[...alternatives,maximum].join("|")})(?![\\s\\S])`);
}
const trace = {type:"string", minLength:1, maxLength:1048576, description:"Exact Workbench trace JSON text, up to 1 MiB. Do not reserialize."};
const mappingKind = {type:"string",enum:["observation","operation"]};
const mode = {type:"string", enum:["behavior","fairness"]};
const solver = {type:"string",enum:["auto","exhaustive","owned"]};
const instance = {type:"string",minLength:1,maxLength:1048576,description:"Optional configuration artifact as exact JSON text, up to 1 MiB."};
const branch = {
  source, scenario:name, property:name, work_limit, trace,
  instance:{...instance,description:"Exact instance_artifact from the temporal violation."},
  through:{type:"integer",minimum:0,maximum:4294967295,description:"Number of original steps to retain."}
};
const selected = {type:"string",minLength:1,maxLength:65536,description:"Compact JSON.stringify of one complete step in report.choices, including its destination."};
const recorded = {
  source, property:name, work_limit,
  recording_report:{type:"string",minLength:1,maxLength:16777216,
    description:"Exact JSON text of a complete, matched Workbench recording check, up to 16 MiB."},
  grounding:{type:"string",minLength:2,maxLength:65536,
    description:"Compact JSON.stringify of typed response bindings, or [] for an unquantified response."}
};
const batchNames = {type:"array",items:name,minItems:1,maxItems:32,uniqueItems:true};
const optional = {
  replay:["explain_fairness","guard_work_limit"],
  replay_diagram:["detail"],
  check:["generation","execution","canonical_keys","include_trace","include_instance"],
  check_all:["scenarios","properties","share_safety"],
  describe:["include_action_locations","include_fairness_groups","include_reduction_choices"],
  check_verified:["instance"],
  inspect_fairness:["instance"],
  check_reduced_safety:["classes","analysis_work_limit"],
  inspect_reduction:["classes","analysis_work_limit"],
  relax_fairness:["instance","evidence_row"],
  compare_fairness:["instance","reuse_graph","coordinates"],
  contrast:["instance","baseline_trace","state","observables"]
};
const required = (operation,key) => !optional[operation]?.includes(key);
const reduction = {source,scenario:name,property:name,work_limit,analysis_work_limit:work_limit,
    classes:{type:"array",minItems:0,maxItems:16,items:{type:"object",additionalProperties:false,
      required:["sort","members"],properties:{sort:name,members:{type:"array",items:name,
        minItems:2,maxItems:17,uniqueItems:true}}}}};
const fields = {
  describe: {source, include_reduction_choices:{type:"boolean",
    description:"List enums with at least two payload-free variants, in declaration order within each enum. Use inspect_reduction to check a proposed group."},
    include_fairness_groups:{type:"boolean",
    description:"Suggest fairness comparison candidates by matching fixed scope and binding expressions. Compare IDs only for the same property in one reply."},
    include_action_locations:{type:"boolean",
    description:"Include editor-locations/v2 with half-open UTF-8 declaration, guard and assignment spans. Omit for compact output."}},
  check: {source, scenario:name, property:name, work_limit,
    include_instance:{type:"boolean",description:"Return instance_artifact as exact JSON text when this check selected a configuration, otherwise null. Pass unchanged as instance to check_verified."},
    include_trace:{type:"boolean",description:"Return the exact trace for a witnessed execution, otherwise null. Replay separately. Omit for a compact summary."},
    canonical_keys:{...batchNames,description:"Ordered names of 1–32 distinct maps that uniquely identify anonymous rows. Do not combine with projected generation."},
    generation:{type:"string",enum:["auto","generic","structured","projected"],
      description:"Configuration generation. Defaults to auto. Projected represents unread structural constants."},
    execution:{type:"string",enum:["auto","enumerate"],
      description:"Defaults to auto. Enumerate disables direct initialization and shortcuts for relational actions."}},
  contrast: {source, mode, baseline:name, alternative:name, property:name, work_limit,
    instance:{...instance,description:"Optional common configuration artifact for fairness comparisons only."},
    baseline_trace:trace,
    observables:{type:"array",items:name,minItems:1,maxItems:16,uniqueItems:true,
      description:"Behavior only. Choose declared state variables from describe to compare over the aligned prefix."},
    state:{type:"integer",minimum:0,maximum:4294967295,description:"Optional state in the baseline trace. Zero is the initial state."}},
  replay: {source, trace, work_limit, guard_work_limit:work_limit, explain_fairness:{type:"boolean",
    description:"Include loop fairness and the steps that disable each shown action. Finite replays return null fairness."}},
  replay_diagram: {source, trace, work_limit, detail:{type:"string",enum:["explained","full"],
    description:"Defaults to explained. Use full to include scenario bindings and the initial state."}},
  invariant_coverage: {source, scenario:name, property:name, work_limit},
  pending_coverage: {source, scenario:name, property:name, work_limit},
  check_verified: {source, scenario:name, property:name, work_limit, solver, instance},
  continuation_choices:{...branch,limit:{type:"integer",minimum:1,maximum:64}},
  continuation_check:{...branch,selected},
  inspect_fairness:{source, scenario:name, property:name, work_limit, instance},
  inspect_reduction:reduction,
  check_reduced_safety:reduction,
  inspect_property:{source, scenario:name, property:name, work_limit},
  recording_response:recorded,
  recording_continuation:{...recorded,trigger:{type:"integer",minimum:0,maximum:256,
    description:"State index from triggered_at in recording_response."}},
  check_recording:{source, scenario:name, work_limit, mapping_kind:mappingKind,
    mapping:{type:"string",minLength:1,maxLength:65536,description:"Exact observation or operation mapping JSON text. Preserve the original bytes."},
    recording:{type:"string",minLength:1,maxLength:262144,description:"Exact normalized recording JSON text including its configuration and property."}},
  compare_scenarios:{source, property:name, scenarios:{...batchNames,minItems:2}, solver, work_limit},
  check_all:{source, solver, work_limit, scenarios:batchNames, properties:batchNames,
    share_safety:{type:"boolean",description:"Share compatible safety checks by default. Set false for independent checks. Inspect shared_groups for actual use."}},
  shorten_loop:{source, trace, work_limit},
  relax_fairness:{source,scenario:name,property:name,work_limit,instance,
    evidence_row:{type:"integer",minimum:0,maximum:63,description:"Return the exact edited source and trace for one verified violation. Row zero is the baseline."}},
  compare_fairness:{source,property:name,work_limit,instance,
    scenarios:{type:"array",items:name,minItems:1,maxItems:64,
      description:"Declared scenarios in probe order. Repeats are distinct rows."},
    coordinates:{type:"array",minItems:1,maxItems:64,uniqueItems:true,
      items:{type:"array",maxItems:64,items:{type:"integer",minimum:0,maximum:255}},
      description:"Optional one distinct equal-length vector per distinct scenario. Smaller or equal on every axis and smaller on at least one means lower. Minimality covers listed settings only."},
    reuse_graph:{type:"boolean",description:"Reuse compatible complete graphs by default. Logical charges are unchanged."}},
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

export const toolNames = Object.freeze(Object.keys(fields).map(name=>"model_workbench_"+name));

function request(operation, args) {
  const entries = Object.entries(fields[operation]);
  if (!args || typeof args !== "object" || Array.isArray(args) ||
      Object.keys(args).some(key => !Object.hasOwn(fields[operation],key))) return;
  if (operation === "replay" && Object.hasOwn(args,"guard_work_limit") && args.explain_fairness !== true) return;
  const input = {operation};
  for (const [key, spec] of entries) {
    if (!Object.hasOwn(args,key)) {
      if (!required(operation,key)) continue;
      return;
    }
    const value = args[key];
    if (spec === work_limit) {
      if (typeof value !== "string" || !workLimitPattern.test(value)) return;
    } else if (key === "classes") {
      if (!Array.isArray(value) || value.length>16) return;
      const sorts = new Set();
      let swaps = 0;
      input.classes = [];
      for (const group of value) {
        if (!group || typeof group!=="object" || Array.isArray(group) ||
            !Object.hasOwn(group,"sort") || !Object.hasOwn(group,"members") ||
            Object.keys(group).length!==2) return;
        const {sort,members} = group;
        if (!validText(sort,name.maxLength) || sorts.has(sort) || !Array.isArray(members) ||
            members.length<2 || members.length>17 || new Set(members).size!==members.length ||
            !Array.from(members).every(member=>validText(member,name.maxLength))) return;
        swaps += members.length-1;
        if (swaps>16) return;
        sorts.add(sort);
        input.classes.push({sort,members:[...members]});
      }
      continue;
    } else if (key === "coordinates") {
      if (!Array.isArray(value) || value.length !== input.scenarios.length ||
          new Set(input.scenarios).size !== value.length ||
          !Array.from(value).every(point=>Array.isArray(point) && point.length <= 64 &&
            point.length === value[0].length && Array.from(point).every(axis=>
              Number.isInteger(axis) && axis >= 0 && axis <= 255))) return;
      const points = value.map(point=>[...point]);
      if (new Set(points.map(point=>point.join(","))).size !== points.length) return;
      input.coordinates = points;
      continue;
    } else if (spec.type === "array") {
      if ((key === "observables" && args.mode !== "behavior") || !Array.isArray(value) || value.length < spec.minItems ||
          value.length > spec.maxItems || (spec.uniqueItems && new Set(value).size !== value.length) ||
          !Array.from(value).every(item=>validText(item,spec.items.maxLength))) return;
    } else if (spec.type === "boolean") {
      if (typeof value !== "boolean") return;
    } else if (spec.type === "integer") {
      if (!Number.isInteger(value) || value < spec.minimum || value > spec.maximum) return;
    } else if (spec.enum) {
      if (!spec.enum.includes(value)) return;
    } else if (!validText(value,spec.maxLength)) return;
    input[key] = Array.isArray(value) ? [...value] : value;
  }
  if (operation === "inspect_reduction" || operation === "check_reduced_safety") {
    const {source,operation:op,classes=[],...selection} = input;
    return {operation:op,source,request:{...selection,classes}};
  }
  if (operation === "describe") input.include_variables = true;
  if (operation === "resolve_bundle" && /[^A-Za-z0-9_-]/.test(input.entry)) return;
  if (operation === "recording_response" || operation === "recording_continuation") {
    try {
      const bindings = JSON.parse(input.grounding);
      if (!Array.isArray(bindings) || JSON.stringify(bindings) !== input.grounding) return;
      input.grounding = bindings;
    } catch { return; }
  }
  if (operation === "continuation_choices") {
    input.operation = "continuation";
    input.command = {kind:"choices",limit:input.limit};
    delete input.limit;
  }
  if (operation === "continuation_check") {
    try {
      const step = JSON.parse(input.selected);
      // Reject duplicate keys and lossy number conversions before forwarding.
      if (JSON.stringify(step) !== input.selected || typeof step?.action !== "string" ||
          !Array.isArray(step.arguments) || !Array.isArray(step.destination)) return;
      input.operation = "continuation";
      input.command = {kind:"check",selected:step};
      delete input.selected;
    } catch { return; }
  }
  if (operation === "check" || operation === "check_verified") {
    input.options = {work_limit:input.work_limit};
    if (operation === "check") {
      input.options.generation = input.generation ?? "auto";
      input.options.execution = input.execution ?? "auto";
      if (input.canonical_keys) {
        input.options.symmetry = {keys:input.canonical_keys};
        delete input.canonical_keys;
      }
      delete input.generation;
      delete input.execution;
    }
    delete input.work_limit;
  }
  return input;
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
        inputSchema:{type:"object",properties,required:Object.keys(properties).filter(key => required(operation,key)),additionalProperties:false},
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

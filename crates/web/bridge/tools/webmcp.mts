import {tools, type ToolOperation, type ToolRequest} from "./tool-registry.mjs";
import {readSummary, type Summary} from "./tool-summary.js";
import type {ModelContext} from "./model-context.js";
import {receiptResult, usesReceipt} from "./tool-evidence.js";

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

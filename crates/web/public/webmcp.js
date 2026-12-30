// The caller supplies a complete model. No tool receives editor or application state.
const bytes = new TextEncoder();
const validText = (value, max) => typeof value === "string" && value.length <= max &&
  value.trim() !== "" && !/[\uD800-\uDFFF]/u.test(value) && bytes.encode(value).length <= max;
const source = {type:"string", minLength:1, maxLength:262144, description:"Complete UTF-8 model, up to 262144 bytes."};
const name = {type:"string", minLength:1, maxLength:65536};
const fields = {
  describe: {source},
  check: {source, scenario:name, property:name, work_limit:{type:"string", pattern:"^(0|[1-9][0-9]{0,6})$", description:"Decimal work allowance from 0 through 5000000."}}
};

function request(operation, args) {
  const keys = Object.keys(fields[operation]);
  if (!args || typeof args !== "object" || Array.isArray(args) ||
      Object.keys(args).length !== keys.length || !keys.every(key => Object.hasOwn(args,key)) ||
      !validText(args.source, source.maxLength)) return;
  if (operation === "describe") return {operation,source:args.source};
  if (!validText(args.scenario,name.maxLength) || !validText(args.property,name.maxLength) ||
      typeof args.work_limit !== "string" || !/^(0|[1-9][0-9]{0,6})$/.test(args.work_limit) ||
      Number(args.work_limit) > 5000000) return;
  return {operation,source:args.source,scenario:args.scenario,property:args.property,
    options:{work_limit:args.work_limit}};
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
      worker.onmessage = event => finish(event.data);
      worker.postMessage(input);
    } catch { failed(); }
  });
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
        description:operation === "describe"
          ? "List declared scenario and property pairs for a supplied finite model. Does not check the design or validate all expressions."
          : "Check one supplied model and exact declared pair with ordinary exhaustive checking. A cutoff is inconclusive. Returns a summary without witness or trace.",
        inputSchema:{type:"object",properties,required:Object.keys(properties),additionalProperties:false},
        annotations:{readOnlyHint:true,untrustedContentHint:true},
        async execute(args, options) {
          if (!ready || controller.signal.aborted) return {status:"unavailable"};
          const signal = options?.signal
            ? AbortSignal.any([controller.signal, options.signal])
            : controller.signal;
          return run(request(operation,args), signal);
        }
      },{signal:controller.signal});
    }
    ready = true;
  } catch {
    controller.abort();
    console.warn("Model Workbench browser tools unavailable.");
  }
}

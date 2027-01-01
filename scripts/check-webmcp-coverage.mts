import type {Page, Route} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {InvariantCoverageToolArguments} from "@workbench/invariant-coverage-tool-arguments";
import type {PendingCoverageToolArguments} from "@workbench/pending-coverage-tool-arguments";

type CoverageCase =
  | ["invariant_coverage", InvariantCoverageToolArguments]
  | ["pending_coverage", PendingCoverageToolArguments];

// Retain the exact request identity but corrupt a nested observation after WASM.
export async function checkCoverage(page: Page, source: string, backup: string) {
  await checkFinalHop(page,source,backup);
  const path = "**/workbench/tool-worker.js";
  const corrupt = async (route: Route) => {
    const worker = await route.fetch();
    const script = await worker.text();
    const anchor = "const {raw,reply,receipt,presentationSha256} = await engineReply(session,request);";
    if (script.split(anchor).length!==2) throw Error("Expected one coverage response site");
    await route.fulfill({response:worker,body:script.replace(anchor,anchor+`
      const report = reply.report;
      if (request.operation === "invariant_coverage") {
        if (report.verdict === "cutoff") {
          report.actions.rows[0].finding = "disabled";
        } else if (request.work_limit === "4999999") {
          report.actions.rows.pop();
        } else if (request.work_limit === "4999998") {
          report.branches.sites = [];
        } else {
          report.branches.sites[0].entered = [true];
        }
      } else if (request.operation === "pending_coverage") {
        const row = report.rows.find(row => row.action === "connectionDrops");
        if (request.work_limit === "4999999") row.action = "differentAction";
        else row.discharging = "1";
      }`)});
  };
  await page.context().route(path,corrupt);
  try {
    await page.evaluate(async ({source,backup}) => {
      const api = document.modelContext;
      if (!api) throw Error("Missing WebMCP browser API");
      const tools = await api.getTools();
      const invariant = {source,scenario:"fifo",property:"ConvergedWhenQuiescent"};
      for (const [name,args] of [
        ["invariant_coverage",{...invariant,work_limit:"1"}],
        ["invariant_coverage",{...invariant,work_limit:"5000000"}],
        ["invariant_coverage",{...invariant,work_limit:"4999999"}],
        ["invariant_coverage",{...invariant,work_limit:"4999998"}],
        ["pending_coverage",{source:backup,scenario:"Standard",property:"BackupFinishes",work_limit:"4999999"}],
        ["pending_coverage",{source:backup,scenario:"Standard",property:"BackupFinishes",work_limit:"5000000"}]
      ] satisfies CoverageCase[]) {
        const tool = tools.find(t => t.name === "model_workbench_"+name);
        if (!tool) throw Error("Missing "+name+" tool");
        const raw = await api.executeTool(tool,args);
        const answer: unknown = typeof raw === "string" ? JSON.parse(raw) : raw;
        if (!answer || typeof answer !== "object" || !("status" in answer) || typeof answer.status !== "string") {
          throw Error("Invalid "+name+" answer");
        }
        if (answer.status !== "execution_error") throw Error("Accepted inconsistent "+name+" at "+args.work_limit+" as "+answer.status);
      }
    },{source,backup});
  } finally {
    await page.context().unroute(path,corrupt);
  }
}

// A message can change after the engine and Worker have both validated it.
async function checkFinalHop(page: Page,source: string,backup: string) {
  const failures = await page.evaluate(async ({source,backup}) => {
    const api = document.modelContext;
    if (!api) throw Error("Missing WebMCP browser API");
    const tools = await api.getTools();
    const original = window.Worker;
    let changed = 0;
    function record(value: unknown): value is Record<string, unknown> {
      return !!value && typeof value === "object" && !Array.isArray(value);
    }
    window.Worker = class extends original {
      constructor(...args: ConstructorParameters<typeof Worker>) {
        super(...args);
        this.addEventListener("message",({data}: MessageEvent<unknown>) => {
          if (!record(data)) return;
          const raw = typeof data["raw"] === "string" ? data["raw"] : undefined;
          const envelope: unknown = raw ? JSON.parse(raw) : data;
          const report = record(envelope) ? envelope["report"] : undefined;
          if (!record(report) || report["verdict"] !== "cutoff") return;
          changed++;
          if (raw) data["raw"] = raw.replace('"verdict":"cutoff"','"verdict":"holds"');
          else { report["verdict"] = "holds"; data["status"] = "checked"; }
        });
      }
    };
    const accepted = [];
    try {
      for (const [operation,args] of [
        ["invariant_coverage",{source,scenario:"fifo",property:"ConvergedWhenQuiescent",work_limit:"1"}],
        ["pending_coverage",{source:backup,scenario:"Standard",property:"BackupFinishes",work_limit:"1"}]
      ] satisfies CoverageCase[]) {
        const tool = tools.find(t=>t.name==="model_workbench_"+operation);
        if (!tool) throw Error("Missing "+operation+" tool");
        const raw = await api.executeTool(tool,args);
        const result: unknown = typeof raw === "string" ? JSON.parse(raw) : raw;
        if (!record(result) || typeof result["status"] !== "string") throw Error("Invalid "+operation+" answer");
        if (result["status"] !== "execution_error") {
          const report = result["report"];
          accepted.push([operation,result["status"],record(report) ? report["verdict"] : undefined]);
        }
      }
      if (changed !== 2) throw Error("Missing coverage mutations");
      return accepted;
    } finally { window.Worker = original; }
  },{source,backup});
  if (failures.length) throw Error("Accepted altered coverage "+JSON.stringify(failures));
}

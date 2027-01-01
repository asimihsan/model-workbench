import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckRequest} from "@workbench/check-request";
import type {VerifiedCheckToolArguments} from "@workbench/verified-check-tool-arguments";

type VerifiedRequest = Extract<CheckRequest, {operation: "check_verified"}>;
type BrowserTool = {name: string};

declare global {
  interface Document {
    readonly modelContext?: {
      getTools(): Promise<BrowserTool[]>;
      executeTool(tool: BrowserTool, args: unknown): Promise<unknown>;
    };
  }
}

// Substitute a result after Worker validation, then send a different real
// query behind the caller's back. Neither may answer the original question.
export async function checkSummary(page: Page, source: string) {
  await page.evaluate(async source => {
    const api = document.modelContext;
    if (!api) throw Error("Missing WebMCP browser API");
    const tool = (await api.getTools()).find(tool => tool.name === "model_workbench_check_verified");
    if (!tool) throw Error("Missing verified check tool");

    function record(value: unknown): value is Record<string, unknown> {
      return typeof value === "object" && value !== null && !Array.isArray(value);
    }

    function reportedResult(value: unknown) {
      if (!record(value) || !record(value["report"]) || !record(value["report"]["result"])) return;
      return value["report"]["result"];
    }

    const Native = Worker;
    const accepted = [];
    const differentChoice = {scenario: "reorderable"} satisfies Pick<VerifiedRequest, "scenario">;
    const lowerAllowance = {work_limit: "1"} satisfies NonNullable<VerifiedRequest["options"]>;
    let mutations = 0;
    for (const field of ["reply", "question", "in-place", "nested"]) {
      window.Worker = class extends Native {
        constructor(...args: ConstructorParameters<typeof Worker>) {
          super(...args);
          if (field === "reply") this.addEventListener("message", ({data}: MessageEvent<unknown>) => {
            const result = reportedResult(data);
            if (result?.["verdict"] === "holds") {
              result["verdict"] = "violation";
              mutations++;
            }
          });
        }

        postMessage(input: unknown, transferOrOptions?: Transferable[] | StructuredSerializeOptions) {
          if (field !== "reply" && record(input) && input["operation"] === "check_verified") {
            if (field === "question") input = {...input, ...differentChoice};
            else if (field === "nested") {
              if (!record(input["options"])) throw Error("Missing normalized check options");
              Object.assign(input["options"], lowerAllowance);
            } else Object.assign(input, differentChoice);
            mutations++;
          }
          if (Array.isArray(transferOrOptions)) super.postMessage(input, transferOrOptions);
          else super.postMessage(input, transferOrOptions);
        }
      };
      try {
        const request = {source, scenario:"fifo", property:"ConvergedWhenQuiescent",
          solver:"auto", work_limit:"5000000"} satisfies VerifiedCheckToolArguments;
        const raw = await api.executeTool(tool, request);
        const result: unknown = typeof raw === "string" ? JSON.parse(raw) : raw;
        if (!record(result) || typeof result["status"] !== "string") throw Error("Invalid verified check response");
        if (result["status"] !== "execution_error") accepted.push([field, result["status"], reportedResult(result)?.["verdict"]]);
      } finally { window.Worker = Native; }
    }
    if (mutations !== 4) throw Error("Missed summary substitutions");
    if (accepted.length) throw Error("Accepted substituted answers "+JSON.stringify(accepted));
  }, source);
}

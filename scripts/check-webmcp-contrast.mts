// Independently challenge browser-generated comparisons with no state filter.
import assert from "node:assert/strict";
import type {Page, Route} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {ContrastToolArguments} from "@workbench/contrast-tool-arguments";
import type {DescribeToolArguments} from "@workbench/describe-tool-arguments";
import type {InspectFairnessToolArguments} from "@workbench/inspect-fairness-tool-arguments";
import type {VerifiedCheckToolArguments} from "@workbench/verified-check-tool-arguments";

type TransportArguments = {
  describe: DescribeToolArguments;
  inspect_fairness: InspectFairnessToolArguments;
  contrast: ContrastToolArguments;
};

function fields(value: unknown): Record<string, unknown> {
  assert(value && typeof value === "object" && !Array.isArray(value), "Expected a contrast object");
  return value as Record<string, unknown>;
}

const evidence: unknown = await import(new URL("../crates/web/public/tool-evidence.js",import.meta.url).href);

const assessment = (report: Record<string, unknown>) => fields(report["assessment"]);
const path = (report: Record<string, unknown>) => fields(assessment(report)["path"]);
const blocked = (report: Record<string, unknown>) => fields(path(report)["blocked_step"]);
const alternative = (report: Record<string, unknown>) => fields(report["alternative"]);
const alternativeResult = (report: Record<string, unknown>) => fields(alternative(report)["result"]);


export function checkBlockedCalls(fixed: unknown, interrupted: unknown) {
  const contrastMatches = fields(evidence)["contrastMatches"];
  assert(typeof contrastMatches === "function", "Missing contrast receipt reader");
  const interruptedReply = fields(interrupted);
  const fixedReply = fields(fixed);
  const hail = {mode:"behavior",baseline:"HailWithShed",alternative:"NoShed",
    property:"BedIsWatered",work_limit:"100000"} satisfies Omit<ContrastToolArguments,"source">;
  assert(contrastMatches(hail,interruptedReply["report"],interruptedReply["source_sha256"]));
  const invalid = fields(structuredClone(interruptedReply["report"]));
  fields(assessment(invalid)["property"])["first_false_state"] = 0;
  assessment(invalid)["disposition"] = "survives";
  assert.equal(contrastMatches(hail,invalid,interruptedReply["source_sha256"]),false);

  const request = {mode:"behavior",baseline:"reorderable",alternative:"fifo",
    property:"ConvergedWhenQuiescent",work_limit:"5000000"} satisfies Omit<ContrastToolArguments,"source">;
  assert(contrastMatches(request,fixedReply["report"],fixedReply["source_sha256"]));
  const mutations: ((report: Record<string, unknown>) => void)[] = [
    r=>blocked(r)["arguments"]=[],
    r=>blocked(r)["action"]="publish",
    r=>blocked(r)["source_state"]=0,
    r=>blocked(r)["call"]=1,
    r=>path(r)["completed_steps"]=0,
    r=>path(r)["blocked_step"]=null,
    r=>assessment(r)["disposition"]="initial_rejected",
    r=>delete r["assessment"],
    r=>delete alternative(r)["result"],
    r=>alternativeResult(r)["outcome"]="unknown",
    r=>fields(alternativeResult(r)["selection"])["scenario"]="reorderable",
    r=>fields(fields(fields(r["baseline"])["result"])["stats"])["work"]="5000001",
  ];
  for (const corrupt of mutations) {
    const copy = fields(structuredClone(fixedReply["report"]));
    corrupt(copy);
    assert.equal(contrastMatches(request,copy,fixedReply["source_sha256"]),false);
  }
}

// The independently written expectations use declaration order. IDs are
// local to one reply and need not match across sources.
export async function checkFairnessHints(page: Page,fair: string) {
  const {compact,lock,policy} = await page.evaluate(async source=>{
    const api = document.modelContext;
    if (!api) throw Error("Missing WebMCP browser API");
    const tool = (await api.getTools()).find(t=>t.name==="model_workbench_describe");
    if (!tool) throw Error("Missing describe tool");
    const describe = async (source: string,include_fairness_groups: boolean): Promise<unknown> => {
      const request = {source,include_fairness_groups} satisfies DescribeToolArguments;
      const reply = await api.executeTool(tool,request);
      return typeof reply==="string" ? JSON.parse(reply) : reply;
    };
    return {
      compact:await describe(source,false),
      lock:await describe(source,true),
      policy:await describe(`model Schedule {
        const enabled: Bool
        var done: Bool
        init { not done }
        action finish() when enabled { done := true }
        temporal Progress = always(not done implies eventually(done))
        scenario Open {}
        scenario On extends Open { bind enabled = true }
        scenario Fair extends On { assume weak_fair(finish()) }
        scenario Off extends Fair { bind enabled = false }
        check Progress in Open
        check Progress in On
        check Progress in Fair
        check Progress in Off
      }`,true)
    };
  },fair);
  const {fairness_groups,...base} = fields(lock);
  assert.deepEqual(base,compact);
  assert.equal(base["status"],"declared");
  assert.deepEqual(fairness_groups,[null,null,null,0,0]);
  assert.deepEqual(fields(policy)["fairness_groups"],[null,0,0,1]);
}

// Mutate a real engine result before the tool worker verifies the receipt.
// Tampering must fail even if the reply still has plausible field types.
export async function checkFairnessTransport(page: Page,source: string) {
  const url = "**/tool-worker.js";
  const change = async (route: Route) => {
    const response = await route.fetch();
    const script = await response.text();
    await route.fulfill({response,body:script + `
      const executeForFairnessTransport = WorkbenchSession.prototype.execute;
      WorkbenchSession.prototype.execute = function (text) {
        const raw = executeForFairnessTransport.call(this,text);
        const request = JSON.parse(text);
        const packet = JSON.parse(raw);
        if (request.operation === "describe" && packet.report?.fairness_groups?.[4] === 0) {
          packet.report.fairness_groups[4] = 1;
        } else if (request.operation === "inspect_fairness" && packet.report?.assumptions) {
          packet.report.assumptions.groups[0].declaring_scenario = "Weak";
        } else if (packet.report?.assessment?.fairness?.rejected?.[0]?.enabled_count === 4) {
          packet.report.assessment.fairness.rejected[0].enabled_count = 3;
        } else {
          return raw;
        }
        return JSON.stringify(packet);
      };
    `});
  };
  await page.route(url,change);
  try {
    const statuses = await page.evaluate(async source=>{
      const api = document.modelContext;
      if (!api) throw Error("Missing WebMCP browser API");
      const tools = await api.getTools();
      const status = async <Tool extends keyof TransportArguments>(name: Tool,args: Omit<TransportArguments[Tool],"source">) => {
        const tool=tools.find(t=>t.name==="model_workbench_"+name);
        if (!tool) throw Error("Missing "+name+" tool");
        const reply = await api.executeTool(tool,{source,...args});
        const result: unknown = typeof reply==="string" ? JSON.parse(reply) : reply;
        if (!result || typeof result !== "object" || !("status" in result)) throw Error("Missing "+name+" status");
        return result.status;
      };
      return [await status("describe",{include_fairness_groups:true}),
        await status("inspect_fairness",{scenario:"Strong",property:"NoStarvation",work_limit:"5000000"}),
        await status("contrast",{mode:"fairness",baseline:"Weak",alternative:"Strong",
          property:"NoStarvation",work_limit:"5000000"})];
    },source);
    assert.deepEqual(statuses,["execution_error","execution_error","execution_error"]);
  } finally {
    await page.unroute(url,change);
  }
}

// A valid engine response for another request still has a valid receipt.
// Simulate dropping, inserting or rewriting a pin at the engine boundary.
export async function checkInspectionPin(page: Page,source: string) {
  const url = "**/tool-worker.js";
  const alter = async (route: Route) => {
    const response = await route.fetch();
    const script = await response.text();
    await route.fulfill({response,body:script + `
      const executeForInspectionPin = WorkbenchSession.prototype.execute;
      WorkbenchSession.prototype.execute = function (text) {
        const sent = JSON.parse(text);
        if (sent.operation !== "inspect_fairness") {
          return executeForInspectionPin.call(this,text);
        }
        if (sent.work_limit === "4999999") {
          sent.scenario = "MissingControl";
        } else if (sent.instance === undefined) {
          const result = JSON.parse(executeForInspectionPin.call(this,JSON.stringify({
            operation:"check_verified",source:sent.source,scenario:"Weak",property:"NoStarvation",
            solver:"auto",options:{work_limit:"5000000"}
          })));
          sent.instance = result.report.instance_artifact;
        } else if (sent.instance.startsWith(" ")) {
          sent.instance = sent.instance.trim();
        } else {
          delete sent.instance;
        }
        return executeForInspectionPin.call(this,JSON.stringify(sent));
      };
    `});
  };
  const pin = await page.evaluate(async source=>{
    const api = document.modelContext;
    if (!api) throw Error("Missing WebMCP browser API");
    const tool = (await api.getTools()).find(t=>t.name==="model_workbench_check_verified");
    if (!tool) throw Error("Missing verified check tool");
    const request = {source,scenario:"Weak",property:"NoStarvation",solver:"auto",work_limit:"5000000"} satisfies VerifiedCheckToolArguments;
    const reply = await api.executeTool(tool,request);
    const result: unknown = typeof reply==="string" ? JSON.parse(reply) : reply;
    if (!result || typeof result !== "object" || !("report" in result)) throw Error("Missing checked report");
    const report = result.report;
    if (!report || typeof report !== "object" || !("instance_artifact" in report)) throw Error("Missing pin artifact");
    return report.instance_artifact;
  },source);
  assert(typeof pin==="string", "Invalid pin artifact");
  await page.route(url,alter);
  try {
    const statuses = await page.evaluate(async ({source,pin})=>{
      const api = document.modelContext;
      if (!api) throw Error("Missing WebMCP browser API");
      const tool = (await api.getTools()).find(t=>t.name==="model_workbench_inspect_fairness");
      if (!tool) throw Error("Missing fairness inspection tool");
      const results=[];
      for (const args of [{},{instance:pin},{instance:" "+pin},{work_limit:"4999999"}]) {
        const request = {source,scenario:"Weak",property:"NoStarvation",work_limit:"5000000",...args} satisfies InspectFairnessToolArguments;
        const reply=await api.executeTool(tool,request);
        const result: unknown = typeof reply==="string" ? JSON.parse(reply) : reply;
        if (!result || typeof result !== "object" || !("status" in result)) throw Error("Missing fairness inspection status");
        results.push(result.status);
      }
      return results;
    },{source,pin});
    // Invalid control requests must surface a diagnostic. They cannot
    // count as a successful rejection of a genuine mismatched pin.
    assert.deepEqual(statuses,["execution_error","execution_error","execution_error","diagnostic"]);
  } finally {
    await page.unroute(url,alter);
  }
}

// Independently challenge browser-generated comparisons with no state filter.
import assert from "node:assert/strict";
import {contrastMatches} from "../crates/web/public/tool-evidence.js";

export function checkBlockedCalls(fixed, interrupted) {
  const hail = {mode:"behavior",baseline:"HailWithShed",alternative:"NoShed",
    property:"BedIsWatered",work_limit:"100000"};
  assert(contrastMatches(hail,interrupted.report,interrupted.source_sha256));
  const invalid = structuredClone(interrupted.report);
  invalid.assessment.property.first_false_state = 0;
  invalid.assessment.disposition = "survives";
  assert.equal(contrastMatches(hail,invalid,interrupted.source_sha256),false);

  const request = {mode:"behavior",baseline:"reorderable",alternative:"fifo",property:"ConvergedWhenQuiescent",work_limit:"5000000"};
  assert(contrastMatches(request,fixed.report,fixed.source_sha256));
  for (const corrupt of [
    r=>r.assessment.path.blocked_step.arguments=[],
    r=>r.assessment.path.blocked_step.action="publish",
    r=>r.assessment.path.blocked_step.source_state=0,
    r=>r.assessment.path.blocked_step.call=1,
    r=>r.assessment.path.completed_steps=0,
    r=>r.assessment.path.blocked_step=null,
    r=>r.assessment.disposition="initial_rejected",
    r=>delete r.assessment, r=>delete r.alternative.result, r=>r.alternative.result.outcome="unknown",
    r=>r.alternative.result.selection.scenario="reorderable", r=>r.baseline.result.stats.work="5000001"
  ]) {
    const copy = structuredClone(fixed.report);
    corrupt(copy);
    assert.equal(contrastMatches(request,copy,fixed.source_sha256),false);
  }
}

// The independently written expectations use declaration order. IDs are
// local to one reply and need not match across sources.
export async function checkFairnessHints(page,fair) {
  const {compact,lock,policy} = await page.evaluate(async source=>{
    const api = document.modelContext;
    const tool = (await api.getTools()).find(t=>t.name==="model_workbench_describe");
    async function describe(source,include_fairness_groups) {
      const reply = await api.executeTool(tool,{source,include_fairness_groups});
      return typeof reply==="string" ? JSON.parse(reply) : reply;
    }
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
  const {fairness_groups,...base} = lock;
  assert.deepEqual(base,compact);
  assert.equal(base.status,"declared");
  assert.deepEqual(fairness_groups,[null,null,null,0,0]);
  assert.deepEqual(policy.fairness_groups,[null,0,0,1]);
}

// Mutate a real engine result before the tool worker verifies the receipt.
// Tampering must fail even if the reply still has plausible field types.
export async function checkFairnessTransport(page,source) {
  const url = "**/tool-worker.js";
  const change = async route => {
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
      const tools = await api.getTools();
      async function status(name,args) {
        const reply = await api.executeTool(tools.find(t=>t.name==="model_workbench_"+name),{source,...args});
        return (typeof reply==="string" ? JSON.parse(reply) : reply).status;
      }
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
export async function checkInspectionPin(page,source) {
  const url = "**/tool-worker.js";
  const alter = async route => {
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
    const tool = (await api.getTools()).find(t=>t.name==="model_workbench_check_verified");
    const reply = await api.executeTool(tool,{source,scenario:"Weak",property:"NoStarvation",solver:"auto",work_limit:"5000000"});
    return (typeof reply==="string" ? JSON.parse(reply) : reply).report.instance_artifact;
  },source);
  assert.equal(typeof pin,"string");
  await page.route(url,alter);
  try {
    const statuses = await page.evaluate(async ({source,pin})=>{
      const api = document.modelContext;
      const tool = (await api.getTools()).find(t=>t.name==="model_workbench_inspect_fairness");
      const results=[];
      for (const args of [{},{instance:pin},{instance:" "+pin},{work_limit:"4999999"}]) {
        const reply=await api.executeTool(tool,{source,scenario:"Weak",property:"NoStarvation",work_limit:"5000000",...args});
        results.push((typeof reply==="string" ? JSON.parse(reply) : reply).status);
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

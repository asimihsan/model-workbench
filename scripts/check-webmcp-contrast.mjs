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

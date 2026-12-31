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

import assert from "node:assert/strict";
import test from "node:test";
import {benOrReplyMatchesOperation} from "./benchmark-build-identity.mts";

test("Ben-Or reports match the options used by the measured requests", () => {
  const reply = (report: object) => ({ok:true,report});
  assert(benOrReplyMatchesOperation("describe",reply({kind:"description"})));
  assert(benOrReplyMatchesOperation("check",reply({kind:"check",trace:null})));
  assert(benOrReplyMatchesOperation("replay",reply({kind:"replay",lasso:null})));
  assert(benOrReplyMatchesOperation("replay",reply({kind:"replay",lasso:{loop_start:0}})));

  for (const kind of ["check_trace_v1","check_artifacts_v1"]) {
    assert(!benOrReplyMatchesOperation("check",reply({kind,trace:null})));
  }
  for (const extra of [{fairness:null},{guards:{}}]) {
    assert(!benOrReplyMatchesOperation("replay",reply({kind:"replay",...extra})));
  }
  assert(!benOrReplyMatchesOperation("describe",reply({kind:"check"})));
  assert(!benOrReplyMatchesOperation("check",{ok:false,error:{}}));
});

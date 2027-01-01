import assert from "node:assert/strict";
import test from "node:test";
import {benchmarkReplyMatchesRequest} from "./benchmark-build-identity.mts";

test("Ben-Or reports match the options used by the measured requests", () => {
  const reply = (report: object) => ({ok:true,report});
  assert(benchmarkReplyMatchesRequest("describe",reply({kind:"description"})));
  assert(benchmarkReplyMatchesRequest("check",reply({kind:"check",trace:null})));
  assert(benchmarkReplyMatchesRequest("replay",reply({kind:"replay",lasso:null})));
  assert(benchmarkReplyMatchesRequest("replay",reply({kind:"replay",lasso:{loop_start:0}})));

  for (const kind of ["check_trace_v1","check_artifacts_v1"]) {
    assert(!benchmarkReplyMatchesRequest("check",reply({kind,trace:null})));
  }
  for (const extra of [{fairness:null},{guards:{}}]) {
    assert(!benchmarkReplyMatchesRequest("replay",reply({kind:"replay",...extra})));
  }
  assert(!benchmarkReplyMatchesRequest("describe",reply({kind:"check"})));
  assert(!benchmarkReplyMatchesRequest("check",{ok:false,error:{}}));
});


test("continuation benchmark replies match the measured controls", () => {
  const choices = {ok:true,report:{kind:"continuation_choices"}};
  const branch = {ok:true,report:{kind:"continuation_check"}};
  assert(benchmarkReplyMatchesRequest("choices",choices));
  assert(benchmarkReplyMatchesRequest("branch",branch));
  assert(!benchmarkReplyMatchesRequest("choices",branch));
  assert(!benchmarkReplyMatchesRequest("branch",choices));
});

test("continuation replay replies match the requested fairness and guard options", () => {
  const replay = {kind:"replay",lasso:{loop_start:0}};
  const explained = {explain_fairness:true};
  const guarded = {...explained,guard_work_limit:"0"};
  assert(benchmarkReplyMatchesRequest("replay",{ok:true,report:{...replay,fairness:{}}},explained));
  assert(!benchmarkReplyMatchesRequest("replay",{ok:true,report:replay},explained));
  assert(benchmarkReplyMatchesRequest("replay",{ok:true,report:{...replay,fairness:{},guards:{}}},guarded));
  assert(!benchmarkReplyMatchesRequest("replay",{ok:true,report:{...replay,fairness:{}}},guarded));
  assert(benchmarkReplyMatchesRequest("replay",{ok:true,report:{...replay,lasso:null,fairness:null}},guarded));
});


test("benchmarks reject optional evidence from options they never request", () => {
  const description = {kind:"description"};
  assert(benchmarkReplyMatchesRequest("describe",{ok:true,report:description}));
  for (const key of ["fairness_groups","reduction_choices","variables","locations","selection"]) {
    assert(!benchmarkReplyMatchesRequest("describe",{ok:true,report:{...description,[key]:[]}}));
  }
  const check = {kind:"verified_check"};
  assert(benchmarkReplyMatchesRequest("check_verified",{ok:true,report:check}));
  assert(!benchmarkReplyMatchesRequest("check_verified",{ok:true,report:{...check,pin_sha256:"0".repeat(64)}}));
});

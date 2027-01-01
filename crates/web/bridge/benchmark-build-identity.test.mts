import assert from "node:assert/strict";
import test from "node:test";
import {plainBenchmarkReplyMatches} from "./benchmark-build-identity.mts";

test("Ben-Or reports match the options used by the measured requests", () => {
  const reply = (report: object) => ({ok:true,report});
  assert(plainBenchmarkReplyMatches("describe",reply({kind:"description"})));
  assert(plainBenchmarkReplyMatches("check",reply({kind:"check",trace:null})));
  assert(plainBenchmarkReplyMatches("replay",reply({kind:"replay",lasso:null})));
  assert(plainBenchmarkReplyMatches("replay",reply({kind:"replay",lasso:{loop_start:0}})));

  for (const kind of ["check_trace_v1","check_artifacts_v1"]) {
    assert(!plainBenchmarkReplyMatches("check",reply({kind,trace:null})));
  }
  for (const extra of [{fairness:null},{guards:{}}]) {
    assert(!plainBenchmarkReplyMatches("replay",reply({kind:"replay",...extra})));
  }
  assert(!plainBenchmarkReplyMatches("describe",reply({kind:"check"})));
  assert(!plainBenchmarkReplyMatches("check",{ok:false,error:{}}));
});


test("continuation benchmark replies match the measured controls", () => {
  const choices = {ok:true,report:{kind:"continuation_choices"}};
  const branch = {ok:true,report:{kind:"continuation_check"}};
  assert(plainBenchmarkReplyMatches("choices",choices));
  assert(plainBenchmarkReplyMatches("branch",branch));
  assert(!plainBenchmarkReplyMatches("choices",branch));
  assert(!plainBenchmarkReplyMatches("branch",choices));
});

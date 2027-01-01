import assert from "node:assert/strict";
import {pathToFileURL} from "node:url";
import test from "node:test";

const path = process.env.WORKBENCH_REPLAY_TOOLS;
assert.ok(path, "run contracts:stage-tool-arguments to stage replay tools");
const {
  replayInputSchema, replayRequest, replayDiagramInputSchema, replayDiagramRequest,
  shortenLoopInputSchema, shortenLoopRequest,
} = await import(pathToFileURL(path).href);
const replay = {source:"m",trace:' {"steps":[ 1 ]}\n',work_limit:"1"};

test("registered replay tools keep their exact option sets and normalized requests", () => {
  const cases = [
    ["replay", replayInputSchema, replayRequest, ["explain_fairness","guard_work_limit"]],
    ["replay_diagram", replayDiagramInputSchema, replayDiagramRequest, ["detail"]],
    ["shorten_loop", shortenLoopInputSchema, shortenLoopRequest, []],
  ];
  for (const [operation,schema,admit,extras] of cases) {
    assert.equal(schema.additionalProperties,false);
    assert.deepEqual(schema.required,Object.keys(replay));
    assert.deepEqual(Object.keys(schema.properties).sort(), [...Object.keys(replay),...extras].sort());
    assert.deepEqual(admit(replay), {operation,...replay});
  }
  assert.deepEqual(replayDiagramInputSchema.properties.detail.enum, ["explained","full"]);
  assert.deepEqual(replayDiagramRequest({...replay,detail:"full"}), {operation:"replay_diagram",...replay,detail:"full"});
  assert.deepEqual(replayRequest({...replay,explain_fairness:true,guard_work_limit:"0"}),
    {operation:"replay",...replay,explain_fairness:true,guard_work_limit:"0"});
});

test("supplied guard allowances depend on requested fairness and preserve zero", () => {
  for (const invalid of [
    {guard_work_limit:"0"}, {explain_fairness:false,guard_work_limit:"0"},
    {explain_fairness:null},{explain_fairness:undefined},
    {explain_fairness:true,guard_work_limit:"5000001"},
    {explain_fairness:true,guard_work_limit:null},
    {explain_fairness:true,guard_work_limit:undefined},{detail:"full"},
  ]) assert.equal(replayRequest({...replay,...invalid}), undefined);
  assert.equal(replayRequest({...replay,explain_fairness:false}).explain_fairness,false);
  assert.equal(replayRequest({...replay,explain_fairness:true,guard_work_limit:"0"}).guard_work_limit,"0");
  for (const detail of [null,undefined,"summary",["full"]]) {
    assert.equal(replayDiagramRequest({...replay,detail}),undefined);
  }
  assert.equal(shortenLoopRequest({...replay,explain_fairness:true}),undefined);
});

test("the three trace boundaries count exact bytes and reject inherited or lossy input", () => {
  for (const admit of [replayRequest,replayDiagramRequest,shortenLoopRequest]) {
    const bound = "🙂".repeat(262_144);
    assert.equal(admit({...replay,trace:bound}).trace,bound);
    for (const trace of [bound+"x","\ud800"," ","\ufeff",""]) {
      assert.equal(admit({...replay,trace}),undefined);
    }
    assert.equal(admit(Object.assign(Object.create({trace:"t"}),{source:"m",work_limit:"1"})),undefined);
  }
});

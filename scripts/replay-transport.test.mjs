import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {pathToFileURL} from "node:url";
import test from "node:test";

const path = process.env.WORKBENCH_REPLAY_WIRE;
assert.ok(path, "run contracts:stage-study-wire to stage the replay adapter");
const {replayReply} = await import(pathToFileURL(path).href);

const source = "m";
const trace = "trace";
const digest = async text => createHash("sha256").update(text).digest("hex");
const selection = {model:"m",scenario:"S",property:"P",scope:{},bindings:[]};
const basis = {
  kind:"replay", selection, instance:{scope:{},bindings:[]}, trace_sha256:await digest(trace),
  witness:{initial:[],steps:[]}, lasso:null, work:"3",
};
const replay = {operation:"replay",source,trace};
const explained = {...replay,explain_fairness:true};
const diagram = {operation:"replay_diagram",source,trace,detail:"full"};
const shorten = {operation:"shorten_loop",source,trace,work_limit:"3"};
const drawing = {
  kind:"replay_diagram_v1", source_sha256:await digest(source), trace_sha256:await digest(trace),
  selection, steps:0, lasso:null, work:"3", mermaid:"sequenceDiagram",
};
const shortening = {
  kind:"loop_shortening_v1", source_sha256:await digest(source), trace_sha256:await digest(trace),
  work_limit:"3", work:"3", outcome:{status:"cutoff",phase:"repetition_scan"},
};

function engine(reply, digestValue) {
  const raw = typeof reply === "string" ? reply : JSON.stringify(reply);
  const receipt = digestValue === undefined ? createHash("sha256").update(raw).digest("hex") : digestValue;
  return {
    request:null, receiptReads:0,
    execute(request) { this.request = JSON.parse(request); return raw; },
    presentation_sha256() { this.receiptReads++; return receipt; },
  };
}

test("reply contracts preserve replay variants, raw messages and digest policy", async () => {
  const cases = [
    [replay,basis,false],
    [explained,{...basis,fairness:null},true],
    [diagram,drawing,true],
    [shorten,shortening,true],
  ];
  for (const [request,report,wantsReceipt] of cases) {
    const answer = {ok:true,report};
    const mocked = engine(answer);
    const result = await replayReply(mocked,request,digest);
    assert.deepEqual(mocked.request, request);
    assert.equal(mocked.receiptReads, wantsReceipt ? 1 : 0);
    assert.deepEqual(result.reply, answer);
    assert.equal(result.raw, JSON.stringify(answer));
    assert.equal(result.presentationSha256, wantsReceipt ? await digest(result.raw) : undefined);
  }
});

test("invalid requests and reply variants cannot bypass presentation policy", async () => {
  const report = {ok:true,report:basis};
  const unused = engine(report);
  await assert.rejects(replayReply(unused,{...replay,work_limit:3},digest), /Invalid replay request/);
  assert.equal(unused.request, null);
  await assert.rejects(replayReply(engine(report),explained,digest), /Invalid replay reply/);
  await assert.rejects(replayReply(engine({ok:true,report:{...basis,fairness:null}}),replay,digest), /Invalid replay reply/);
  await assert.rejects(replayReply(engine(report),diagram,digest), /Invalid replay diagram reply/);
  await assert.rejects(replayReply(engine({ok:true,report:drawing}),shorten,digest), /Invalid loop shortening reply/);
  await assert.rejects(replayReply(engine({ok:true,report:drawing},"stale"),diagram,digest), /changed in transit/);
  const duplicate = JSON.stringify(report).replace('"ok":true','"ok":true,"ok":true');
  await assert.rejects(replayReply(engine(duplicate),replay,digest), /Duplicate key/);
});

test("guarded loop explanations require the paid guard details and exact receipt", async () => {
  const report = {...basis,lasso:{grounding:[],trigger:0,loop_start:0},
    fairness:{kind:"replay_fairness_v1",loop_start:0,loop_positions:1,grounded_rules:0,rules:[]},
    disabling_edges:{kind:"replay_disabling_v1",rules:[]}};
  const guarded = {...explained,guard_work_limit:"0"};
  await assert.rejects(replayReply(engine({ok:true,report}),guarded,digest), /Invalid replay reply/);
  const guards = {kind:"replay_guards_v1",work_limit:"0",work:"0",exhausted:false,unstarted:0,edges:[]};
  const exact = {ok:true,report:{...report,guards}};
  assert.deepEqual((await replayReply(engine(exact),guarded,digest)).reply, exact);
  await assert.rejects(replayReply(engine(exact),explained,digest), /Invalid replay reply/);
});


test("wire schemas close fixed selections and guard spans while allowing named scope keys", async () => {
  const namedScope = {...selection,scope:{Peer:["A","B"]}};
  const named = {ok:true,report:{...basis,selection:namedScope}};
  assert.deepEqual((await replayReply(engine(named),replay,digest)).reply, named);
  const extraSelection = {...namedScope, extra:true};
  await assert.rejects(replayReply(engine({ok:true,report:{...basis,selection:extraSelection}}),replay,digest),
    /Invalid replay reply/);
  await assert.rejects(replayReply(engine({ok:true,report:{...drawing,selection:extraSelection}}),diagram,digest),
    /Invalid replay diagram reply/);

  const looped = {...basis,lasso:{grounding:[],trigger:0,loop_start:0},
    fairness:{kind:"replay_fairness_v1",loop_start:0,loop_positions:1,grounded_rules:0,rules:[]},
    disabling_edges:{kind:"replay_disabling_v1",rules:[]}};
  const guard = {rule:0,source:0,evidence:{status:"false_guard",span:{start:0,end:1}}};
  const answer = {ok:true,report:{...looped,guards:{
    kind:"replay_guards_v1",work_limit:"3",work:"2",exhausted:false,unstarted:0,edges:[guard],
  }}};
  const request = {...explained,guard_work_limit:"3"};
  assert.deepEqual((await replayReply(engine(answer),request,digest)).reply, answer);
  guard.evidence.span.extra = true;
  await assert.rejects(replayReply(engine(answer),request,digest), /Invalid replay reply/);
});


test("diagnostics and output limits do not require a success digest", async () => {
  const error = {ok:false,error:{kind:"input",message:"invalid trace",span:null}};
  const cutoff = {ok:false,error:{kind:"cutoff",message:"output too large",span:null,limit:"output_bytes"}};
  for (const request of [explained,diagram,shorten]) {
    for (const response of [error,cutoff]) {
      const mocked = engine(response);
      mocked.presentation_sha256 = () => undefined;
      const result = await replayReply(mocked,request,digest);
      assert.deepEqual(result.reply, response);
      assert.equal(result.presentationSha256, undefined);
    }
  }
  const malformed = {ok:false,error:{...cutoff.error,kind:"input"}};
  await assert.rejects(replayReply(engine(malformed),explained,digest), /Invalid replay reply/);
});

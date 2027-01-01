import assert from "node:assert/strict";
import {pathToFileURL} from "node:url";
import test from "node:test";

const path = process.env.WORKBENCH_BUNDLE_WIRE;
assert.ok(path, "run contracts:stage-study-wire to stage bundle transport");
const {bundleReply} = await import(pathToFileURL(path).href);
const manifest = {schema:"model-workbench/source-bundle/v1",
  sources:[{id:"app",source:"model Example {}\n",requires:[]}]};
const success = {ok:true,report:{kind:"resolved_bundle",source:"model Example {}\n"}};
const duplicate = {ok:false,error:{kind:"input",message:"duplicate JSON key",span:null}};

function engine(packet) {
  return {
    sent:null,
    execute(input) { this.sent = input; return JSON.stringify(packet); },
    presentation_sha256() {throw Error("Unexpected bundle receipt");},
  };
}

const digest = () => {throw Error("Unexpected digest");};

test("resolving a bundle preserves raw manifest spelling and validates the typed result", async () => {
  const raw = JSON.stringify(manifest,null,2) + "\n";
  const session = engine(success);
  assert.deepEqual(await bundleReply(session,"app",raw,digest),{manifest,reply:success});
  assert.equal(session.sent,`{"operation":"resolve_bundle","entry":"app","bundle":${raw}}`);
  const malformed = engine({ok:true,report:{kind:"resolved_bundle",source:1}});
  await assert.rejects(bundleReply(malformed,"app",raw,digest), /Invalid bundle reply/);
});

test("non-JSON never reaches the engine and duplicate-key diagnostics keep exact input", async () => {
  const session = engine(duplicate);
  assert.equal(await bundleReply(session,"app","{",digest),undefined);
  assert.equal(session.sent,null);
  const raw = JSON.stringify(manifest).replace('"id":"app"','"id":"app","id":"app"');
  assert.deepEqual((await bundleReply(session,"app",raw,digest)).reply,duplicate);
  assert.ok(session.sent.includes(raw));
  await assert.rejects(bundleReply(engine(success),"app",'{"schema":"unknown","sources":[]}',digest),
    /Invalid bundle request/);
});

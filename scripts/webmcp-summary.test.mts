import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import test from "node:test";
import {stagedModule} from "./staged-web-runtime.mjs";

const {sealSummary,readSummary} = await stagedModule("tool-summary.js");

test("a summary binds the request and returns the exact checked bytes", async () => {
  const input = {operation:"check_all",source:"model Test {}",scenarios:["A","B"]};
  const result: {status: "incomplete"; rows: {status: string}[]; note?: string} =
    {status:"incomplete",rows:[{status:"cutoff"}]};
  const packet = await sealSummary(input,structuredClone(result));
  const reading = readSummary(packet,input);
  const rows = packet["rows"];
  assert(Array.isArray(rows));
  const first: unknown = rows[0];
  assert(first && typeof first === "object" && "status" in first);
  first.status = "checked";
  assert.deepEqual(await reading,result);
  await assert.rejects(readSummary(packet,input));
  await assert.rejects(readSummary(result,input));
  const good = await sealSummary(input,result);
  for (const change of [{source:input.source+" "},{scenarios:["B","A"]},{operation:"check"}])
    await assert.rejects(readSummary(good,{...input,...change}));
  result.note="Å";
  result.note+="x".repeat(65536-Buffer.byteLength(JSON.stringify(result)));
  const fingerprint = () => createHash("sha256")
    .update(JSON.stringify(input)+"\n"+JSON.stringify(result)).digest("hex");
  const boundary = await sealSummary(input,result);
  assert.equal(boundary["summary_sha256"],fingerprint());
  assert.deepEqual(await readSummary(boundary,input),result);
  result.note+="x";
  await assert.rejects(readSummary({...result,summary_sha256:fingerprint()},input));
  assert.deepEqual(await readSummary(await sealSummary(input,result),input),{status:"output_limit"});
});

test("untrusted summary packets must carry an own string status", async () => {
  const request = {operation:"describe",source:"model Test {}"};
  const withDigest = (invalid: object) => {
    const text = JSON.stringify(request) + "\n" + JSON.stringify(invalid);
    return {...invalid, summary_sha256: createHash("sha256").update(text).digest("hex")};
  };
  for (const packet of [null, 4, [], Object.create({status:"output_limit"}),
      withDigest({status:4}), withDigest({description:"missing status"})]) {
    await assert.rejects(readSummary(packet,request), /Invalid summary packet/);
  }
  assert.deepEqual(await readSummary({status:"output_limit"},request),{status:"output_limit"});
});

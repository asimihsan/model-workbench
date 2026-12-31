import assert from "node:assert/strict";
import {readFileSync, writeFileSync} from "node:fs";
import {join, resolve} from "node:path";
import {pathToFileURL} from "node:url";

const source = "model Delivery { var done: Bool init { not done } action finish() when not done { done := true } temporal P = always(true implies eventually(done)) scenario S {} check P in S }";
const request = {operation: "relax_fairness", source, scenario: "S", property: "P", work_limit: "100000"};
const load = async distribution => {
  const packagePath = join(resolve(distribution), "pkg");
  const engine = await import(pathToFileURL(join(packagePath, "engine.js")));
  engine.initSync({module: readFileSync(join(packagePath, "engine_bg.wasm"))});
  return engine;
};
const wire = "fairness.report.wire";
const budget = "fairness.inspection.budget";
const consistency = "fairness.report.consistency";

const [mode, corpus, decisions, generated, ...distributions] = process.argv.slice(2);
assert.ok(distributions.length >= 1, "missing solver distribution");
if (mode === "corpus") {
  const engine = await load(distributions[0]);
  const rawResponse = engine.execute(JSON.stringify(request));
  const response = JSON.parse(rawResponse);
  assert.equal(response.ok, true);
  // Mutants are independent report specimens. Every boundary receives the exact same specimen bytes.
  const report = response.report.relaxation;
  assert.ok(report.rows.length >= 1);
  const cases = [];
  const add = (name, text, shape, rule) => cases.push({name, text, shape, rule});
  const serialized = JSON.stringify(report);
  assert.ok(rawResponse.includes(`"relaxation":${serialized}`), "fixture differs from original engine bytes");
  add("engine report", serialized, true, null);
  for (const [work, limit, rule] of [
    ["0", "0", null], ["1", "0", budget], ["2", "10", null], ["10", "2", budget],
    ["9007199254740992", "9007199254740993", null], ["9007199254740993", "9007199254740992", budget],
    ["18446744073709551614", "18446744073709551615", null],
    ["18446744073709551615", "18446744073709551615", null],
    ["18446744073709551615", "18446744073709551614", budget],
  ]) {
    add(`inspection ${work} / ${limit}`, JSON.stringify({...report, inspection_work: work, inspection_limit: limit}), true, rule);
  }
  for (const value of ["00", "18446744073709551616", "1\n", 1]) {
    add(`invalid decimal ${JSON.stringify(value)}`, JSON.stringify({...report, inspection_limit: value}), false, wire);
  }
  const shifted = structuredClone(report);
  shifted.rows[0].ordinal = 1;
  add("incorrect first row ordinal", JSON.stringify(shifted), true, consistency);
  add("duplicate allowance", serialized.replace('"inspection_limit":', '"inspection_limit":"0","inspection_limit":'), true, wire);
  shifted.inspection_work = "10";
  shifted.inspection_limit = "2";
  const overrun = JSON.stringify(shifted);
  add("inspection overrun precedes inconsistent row", overrun, true, budget);
  add("duplicate token precedes inspection overrun", overrun.replace('"inspection_limit":', '"inspection_limit":"0","inspection_limit":'), true, wire);
  const [before, after] = serialized.split('"scenario":"S"');
  assert.ok(before !== undefined && after !== undefined);
  const bytes = Buffer.concat([Buffer.from(before + '"scenario":"'), new Uint8Array([0xed, 0xa0, 0x80]), Buffer.from('"' + after)]);
  cases.push({name: "invalid UTF-8 in scenario", bytes: Array.from(bytes), shape: null, rule: wire});
  add("positional array", "[]", false, wire);
  writeFileSync(corpus, cases.map(value => JSON.stringify(value)).join("\n") + "\n", {flag: "wx"});
} else {
  assert.equal(mode, "check");
  const cases = readFileSync(corpus, "utf8").trimEnd().split("\n").map(line => JSON.parse(line));
  const native = readFileSync(decisions, "utf8").trimEnd().split("\n").map(line => JSON.parse(line));
  assert.equal(native.length, cases.length);
  const {default: validate} = await import(pathToFileURL(join(resolve(generated), "report-validate.mjs")));
  const engines = await Promise.all(distributions.map(load));
  for (const [index, {name, text, bytes, shape, rule}] of cases.entries()) {
    const original = bytes ? new Uint8Array(bytes) : Buffer.from(text, "utf8");
    if (shape === null) assert.throws(() => new TextDecoder("utf-8", {fatal: true}).decode(original));
    else assert.equal(validate(JSON.parse(text)), shape, `parsed shape: ${name}`);
    assert.equal(native[index], rule, `native rule: ${name}`);
    for (const [profile, engine] of engines.entries()) {
      assert.equal(engine.fairness_relaxation_issue(original) ?? null, rule, `${distributions[profile]} rule: ${name}`);
    }
  }
  console.log(`${cases.length} report specimens matched shape and native/WASM verification expectations`);
}

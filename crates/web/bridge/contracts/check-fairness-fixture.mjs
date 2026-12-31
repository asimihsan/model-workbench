import assert from "node:assert/strict";
import {execFileSync} from "node:child_process";
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from "node:fs";
import {join,resolve} from "node:path";
import {tmpdir} from "node:os";
import {fileURLToPath,pathToFileURL} from "node:url";

const [mode, corpusPath, directory, decisionsPath, ...engines] = process.argv.slice(2);
const make = (fields, shape, raw = shape) => ({text:`{${fields}}`,shape,raw});
const cases = [];
for (let value = 0; value < 256; value++) {
  cases.push(make(`"work_limit":"0","evidence_row":${value}`,value <= 63));
}
for (const token of ["-1","256","null","true",'"1"',"1.5"]) {
  cases.push(make(`"work_limit":"0","evidence_row":${token}`,false));
}
for (const token of ["1.0","1e0","-0","1.00000000000000001",'1,"evidence_row":2']) {
  cases.push(make(`"work_limit":"0","evidence_row":${token}`,true,false));
}
for (const value of ["0","1","4999999","5000000","5000001","9007199254740991",
  "9007199254740993","18446744073709551615"]) {
  cases.push(make(`"work_limit":${JSON.stringify(value)}`,true));
}
for (const value of ["00","+1","-1","1\n","18446744073709551616",0,null]) {
  cases.push(make(`"work_limit":${JSON.stringify(value)}`,false));
}
cases.push(make('"work_limit":"0","extra":1',false),make('"evidence_row":1',false));
for (const text of ['[1,"0"]','null','1']) cases.push({text,shape:false,raw:false});

if (mode === "corpus") {
  writeFileSync(corpusPath, cases.map(test=>test.text).join("\n")+"\n", {flag:"wx"});
} else {
  assert.equal(mode,"check");
  const root=resolve(directory);
  const {default:validate}=await import(pathToFileURL(join(root,"validate.mjs")));
  const native=readFileSync(decisionsPath,"utf8").trimEnd().split("\n");
  assert.equal(native.length,cases.length);
  assert.equal(readFileSync(corpusPath,"utf8"),cases.map(test=>test.text).join("\n")+"\n");
  for (const [index,{text,shape,raw}] of cases.entries()) {
    assert.equal(validate(JSON.parse(text)),shape,`parsed contract: ${text}`);
    assert.equal(native[index],String(raw),`raw contract: ${text}`);
  }
  const request = JSON.stringify({
    operation:"relax_fairness",
    source:"model Delivery { var done: Bool init { not done } action finish() when not done { done := true } temporal P = always(true implies eventually(done)) scenario S {} check P in S }",
    scenario:"S", property:"P",
  });
  for (const distribution of engines) {
    const pkg = join(resolve(distribution),"pkg");
    const engine = await import(pathToFileURL(join(pkg,"engine.js")));
    engine.initSync({module:readFileSync(join(pkg,"engine_bg.wasm"))});
    for (const {text,raw} of cases) {
      const message = text.startsWith("{") ? request.slice(0,-1)+","+text.slice(1) : text;
      const result = JSON.parse(engine.execute(message));
      assert.equal(result.ok,raw,`${distribution}: ${text}`);
    }
    console.log(`${distribution}: raw decisions match the native fixture`);
  }
  const temporary=mkdtempSync(join(tmpdir(),"workbench-fairness-types-"));
  try {
    const types=join(temporary,"fixture-types.mts");
    writeFileSync(types,`
import validate from ${JSON.stringify(join(root,"validate.mjs"))};
import type { FairnessSelection } from ${JSON.stringify(join(root,"selection.js"))};
declare const data: unknown;
if (validate(data)) {
    const selection: FairnessSelection = data;
    const ordinal: number | undefined = selection.evidence_row;
    const workLimit: string = selection.work_limit;
    void [ordinal, workLimit];
    // @ts-expect-error The public field is evidence_row.
    void selection.evidnce_row;
}
const absent: FairnessSelection = {work_limit:"0"};
const present: FairnessSelection = {work_limit:"0",evidence_row:1};
// @ts-expect-error A work limit is required.
const missingLimit: FairnessSelection = {evidence_row:1};
// @ts-expect-error Work limits are decimal strings.
const numericLimit: FairnessSelection = {work_limit:1};
// @ts-expect-error A present ordinal may not be null.
const nullOrdinal: FairnessSelection = {work_limit:"0",evidence_row:null};
// @ts-expect-error The ordinal is numeric.
const wrong: FairnessSelection = {work_limit:"0",evidence_row:"1"};
// @ts-expect-error A present ordinal may not be undefined.
const omittedInstead: FairnessSelection = {work_limit:"0",evidence_row:undefined};
`,{flag:"wx"});
    execFileSync(process.execPath,[fileURLToPath(new URL("../node_modules/typescript/bin/tsc",import.meta.url)),
      "--strict","--exactOptionalPropertyTypes","--noUncheckedIndexedAccess","--module","NodeNext","--noEmit",types],{stdio:"inherit"});
  } finally {
    rmSync(temporary,{recursive:true,force:true});
  }
  console.log(`Fairness selection checked ${cases.length} inputs with separate raw and parsed expectations`);
}

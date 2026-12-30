// Exercise the browser registration surface against the actual packaged engine.
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {createRequire} from "node:module";
import {resolve} from "node:path";
import {readFile} from "node:fs/promises";
import {serveSite} from "./site-server.mjs";

const require = createRequire(new URL("../crates/web/bridge/package.json", import.meta.url));
const {chromium, expect} = require("@playwright/test");
const root = resolve(process.argv[2] ?? "target/site");
const source = await readFile(root+"/examples/rollback/rollback.model","utf8");
const {server,origin} = await serveSite(root);
const browser = await chromium.launch({args:["--enable-features=WebMCP"]});
try {
  const page = await browser.newPage();
  const requests = [];
  page.on("request", r => requests.push([r.method(),r.url()]));
  await page.goto(origin+"/nested/site/workbench/?example=fencing");
  await expect(page.locator("#run")).toBeEnabled();
  // Keep a different, locally edited model visible throughout the agent investigation.
  await page.locator("#source-file").setInputFiles({name:"canary.model",mimeType:"text/plain",
    buffer:Buffer.from("// EDITOR_ONLY\n"+source)});
  await expect(page.locator(".cm-content")).toContainText("EDITOR_ONLY");
  await expect.poll(() => page.evaluate(async () => (await document.modelContext.getTools()).length)).toBe(2);
  const answers = await page.evaluate(async source => {
    const api = document.modelContext;
    const tools = await api.getTools();
    async function invoke(name,args) {
      const tool = tools.find(t => t.name === "model_workbench_"+name);
      const result = await api.executeTool(tool,args);
      return typeof result === "string" ? JSON.parse(result) : result;
    }
    const args = {source,scenario:"fifo",property:"ConvergedWhenQuiescent",work_limit:"5000000"};
    const predicate = "Y".repeat(177);
    const generated = "model Demo { predicate "+predicate+" = true " +
      Array.from({length:270},(_,i)=>"scenario S"+i+" {} find instance "+predicate+" in S"+i).join(" ")+" }";
    return [
      await invoke("describe",{source}),
      await invoke("check",args),
      await invoke("check",{...args,scenario:"reorderable"}),
      await invoke("check",{...args,work_limit:"0"}),
      await invoke("check",{...args,scenario:"Missing"}),
      await invoke("describe",{source:generated}),
      await invoke("describe",{source:generated.replaceAll(predicate,"Y".repeat(260))}),
      await invoke("describe",{source:"model Demo { sig C predicate P = true scenario S { scope C = exactly 4097 } find instance P in S }"})
    ];
  },source);
  const [description,fifo,broken,zero,missing,large,oversized,allocation] = answers;
  assert.equal(description.queries.length,4);
  assert.equal(fifo.outcome,"holds");
  assert.equal(fifo.stats.states,"6");
  assert.equal(broken.outcome,"violation");
  assert.equal(zero.status,"cutoff");
  assert.equal(zero.outcome,"cutoff");
  assert.equal(zero.stats.work,"0");
  assert.equal(allocation.status,"diagnostic");
  assert.equal(allocation.kind,"cutoff");
  assert.equal(missing.status,"diagnostic");
  assert.equal(large.queries.length,270);
  assert.equal(oversized.status,"output_limit");
  for (const result of answers) {
    assert(Buffer.byteLength(JSON.stringify(result)) <= 65536);
    assert(!JSON.stringify(result).includes("EDITOR_ONLY"));
  }
  for (const result of answers.slice(0,5)) {
    assert.equal(result.source_sha256, createHash("sha256").update(source).digest("hex"));
  }
  await expect(page.locator(".cm-content")).toContainText("EDITOR_ONLY");
  assert(requests.every(([method,url])=>method==="GET" && new URL(url).origin===origin && !url.includes("EDITOR_ONLY")));
  console.log("WebMCP",browser.version(), "native discovery, isolation, finite results and response limits passed");
} finally {
  await browser.close();
  server.close();
}

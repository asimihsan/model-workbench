import {runWebMcpEvidence} from "./check-webmcp-evidence.mts";
import {checkScenarios,checkScenarioDrift} from "./check-webmcp-scenarios.mts";
import {checkSummary} from "./check-webmcp-summary.mts";
import {checkColdReduction} from "./check-webmcp-reduction.mts";
// Exercise the browser registration surface against the actual packaged engine.
import {checkSelectedPin} from "./check-webmcp-pair.mts";
import {checkCoverage,checkPendingCoverageReports} from "./check-webmcp-coverage.mts";
import {checkFairnessReports} from "./check-webmcp-fairness-reports.mts";
import {checkReductionReports} from "./check-webmcp-reduction-reports.mts";
import {checkContinuationReports} from "./check-webmcp-continuation-reports.mts";
import {checkPolicy} from "./check-webmcp-policy.mts";
import {checkBatch} from "./check-webmcp-batch.mts";
import {checkRecording} from "./check-webmcp-recording.mts";
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {createRequire} from "node:module";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";
import {readFile} from "node:fs/promises";
import {checkInspectionPin,checkBlockedCalls,checkFairnessHints,checkFairnessTransport} from "./check-webmcp-contrast.mts";
import {diagramMatches,replayMatches} from "../crates/web/public/tool-evidence.js";
import {checkBundle} from "./check-webmcp-bundle.mts";
import {serveSite} from "./site-server.mjs";

const require = createRequire(new URL("../crates/web/bridge/package.json", import.meta.url));
const {chromium, expect} = require("@playwright/test");
const root = resolve(process.argv[2] ?? "target/site");
const {toolNames} = await import(pathToFileURL(root+"/workbench/webmcp.js"));
const packaged=await import(pathToFileURL(root+"/workbench/pkg/engine.js"));
packaged.initSync({module:await readFile(root+"/workbench/pkg/engine_bg.wasm")});
const selectionSession=new packaged.WorkbenchSession();
try {
  await checkSelectedPin(selectionSession,(await import(pathToFileURL(root+"/workbench/tool-evidence.js"))).receiptResult);
} finally { selectionSession.free(); }
const source = await readFile(root+"/examples/rollback/rollback.model","utf8");
const changed = await readFile(new URL("../crates/workbench/tests/fixtures/behavior-contrast-prefix.model",import.meta.url),"utf8");
const publishing = await readFile(new URL("../examples/structural-proof/publishing.model",import.meta.url),"utf8");
const fair = await readFile(root+"/examples/fair-lock/fair_lock.model","utf8");
const {server,origin} = await serveSite(root);
const browser = await chromium.launch({args:["--enable-features=WebMCP"]});
try {
  await checkColdReduction(browser,origin,source,toolNames.length);
  const page = await browser.newPage();
  const requests = [];
  page.on("request", r => requests.push([r.method(),r.url()]));
  await page.goto(origin+"/nested/site/workbench/?example=fencing");
  await expect(page.locator("#run")).toBeEnabled();
  // Keep a different, locally edited model visible throughout the agent investigation.
  await page.locator("#source-file").setInputFiles({name:"canary.model",mimeType:"text/plain",
    buffer:Buffer.from("// EDITOR_ONLY\n"+source)});
  await expect(page.locator(".cm-content")).toContainText("EDITOR_ONLY");
  await expect.poll(() => page.evaluate(async () => (await document.modelContext.getTools()).map(t=>t.name).sort())).toEqual([...toolNames].sort());
  await checkPolicy(page,source,await readFile(root+"/examples/pip/packages.model","utf8"),fair);
  await checkBatch(page,source);
  await checkScenarios(page,source);
  await checkScenarioDrift(page,source);
  await checkFairnessHints(page,fair);
  await checkInspectionPin(page,fair);
  await checkFairnessTransport(page,fair);
  await checkBundle(page,root);
  await checkRecording(page);
  const backup = await readFile(root+"/workbench/examples/backup-upload.model","utf8");
  await checkSummary(page,source);
  await checkCoverage(page,source,backup);
  const delivery = await readFile(root+"/examples/delivery-policy/order_delivery.model","utf8");
  const garden = await readFile(new URL("../examples/outcome-inventory/garden.model",import.meta.url),"utf8");
  const printShop = await readFile(new URL("../examples/print-shop/print_shop.model",import.meta.url),"utf8");
  const outbox = await readFile(new URL("../examples/transactional-outbox/outbox.model",import.meta.url),"utf8");
  await checkFairnessReports(page,{source,fair,outbox,printShop});
  await checkReductionReports(page,source,delivery);
  await checkContinuationReports(page,source,delivery);
  await checkPendingCoverageReports(page,source,backup);
  const answers = await runWebMcpEvidence(page,{source,changed,fair,publishing,garden});
  const [description,fifo,broken,zero,missing,large,oversized,allocation,
    interrupted,fixed,replayed,stale,limited,reverse,different,fairness,shortReplay,partial,incompatible,failed,
    padded,drawing,loop,oldDrawing,edited,short,legacy,lasso,legacyEnvelope,legacyPayload,
    exercised,blocked,unfinished,violated,nonInvariant,folded,
    verified,pinned,invalidSolver,stalePin,impossible,limitedProof,behavior,reproduced] = answers;
  assert.equal(verified.status,"checked");
  assert.equal(verified.report.result.solver.selected,"owned");
  assert.equal(verified.report.result.verdict,"holds");
  assert.deepEqual(verified.report.result.evidence.basis,{kind:"checked_contradiction",phase:"target"});
  assert.equal(pinned.report.result.solver.reason,"pinned_configuration");
  assert.equal(pinned.report.result.verdict,"holds");
  assert.equal(pinned.report.pin_sha256, createHash("sha256").update(verified.report.instance_artifact).digest("hex"));
  assert(!Object.hasOwn(verified.report,"pin_sha256"));
  assert.equal(invalidSolver.kind,"unsupported");
  assert.equal(stalePin.status,"diagnostic");
  assert.equal(impossible.report.result.verdict,"no_admissible_configuration");
  assert.equal(impossible.report.result.evidence.basis.phase,"facts");
  assert.equal(limitedProof.status,"cutoff");
  assert.equal(limitedProof.report.result.evidence.basis.kind,"incomplete");
  assert.equal(behavior.report.result.verdict,"violation");
  assert.equal(reproduced.status,"valid_replay");
  for (const [answer,states,seen] of [[exercised,"6",true],[blocked,"3",false]]) {
    assert.equal(answer.status,"checked");
    assert.equal(answer.report.verdict,"holds");
    assert.equal(answer.report.states,states);
    assert.equal(answer.report.branches.exhaustive,true);
    assert.deepEqual(answer.report.branches.sites[0].entered,[true,seen]);
    assert.equal(answer.report.actions.rows.find(row=>row.action==="deliver").finding,seen?"changing":"disabled");
  }
  assert.equal(unfinished.status,"cutoff");
  assert.equal(unfinished.report.branches.exhaustive,false);
  assert.equal(unfinished.report.actions.rows.find(row=>row.action==="deliver").finding,"unknown");
  assert.equal(violated.report.verdict,"violation");
  assert.equal(violated.report.actions.exhaustive,false);
  assert.equal(nonInvariant.status,"diagnostic");
  assert.equal(folded.status,"checked");
  assert.equal(folded.report.verdict,"holds");
  assert.equal(folded.report.branches.status,"unsupported");
  assert.equal(folded.report.actions.exhaustive,true);
  assert.equal(drawing.status,"replayed_diagram");
  assert.equal(drawing.report.steps,4);
  assert.equal(drawing.report.work,replayed.report.work);
  assert.equal(loop.report.steps,7);
  assert.match(loop.report.mermaid,/loop /);
  assert.equal(oldDrawing.report.mermaid,drawing.report.mermaid);
  assert.equal(edited.kind,"invalid_replay");
  assert.equal(short.kind,"cutoff");
  for (const change of [{steps:3},{source_sha256:""},{mermaid:""},{work:"5000001"},{lasso:{}}]) {
    assert.equal(diagramMatches({...drawing.report,...change},fixed.report.baseline.replay.trace,
      fixed.source_sha256,replayed.report.trace_sha256,"5000000"),false);
  }
  assert.equal(partial.status,"cutoff");
  assert.equal(partial.report.assessment.path.status,"blocked");
  assert.equal(partial.report.alternative.result.outcome,"cutoff");
  assert.equal(incompatible.kind,"unsupported");
  assert.equal(failed.status,"error");
  assert.equal(failed.report.alternative.search_status,"unstarted");
  assert.equal(padded.status,"valid_replay");
  assert.notEqual(padded.report.trace_sha256,replayed.report.trace_sha256);
  for (const receipt of [legacy,legacyEnvelope,legacyPayload]) assert.equal(receipt.status,"valid_replay");
  assert.equal(lasso.report.witness.steps.length,7);
  assert(lasso.report.lasso);
  checkBlockedCalls(fixed,interrupted);
  for (const corrupt of [r=>r.selection={}, r=>delete r.witness.initial, r=>r.witness.steps.pop(), r=>r.selection.scenario="fifo"]) {
    const copy = structuredClone(replayed.report);
    corrupt(copy);
    assert.equal(replayMatches(copy,fixed.report.baseline.replay.trace,replayed.source_sha256,
      replayed.report.trace_sha256,"5000000"),false);
  }
  assert.equal(fixed.status,"complete");
  assert.equal(fixed.report.assessment.path.status,"blocked");
  assert.equal(fixed.report.alternative.result.outcome,"holds");
  assert.equal(replayed.status,"valid_replay");
  assert.equal(replayed.report.witness.steps.length,4);
  assert.equal(replayed.report.trace_sha256,createHash("sha256").update(fixed.report.baseline.replay.trace).digest("hex"));
  assert.equal(stale.kind,"invalid_replay");
  assert.equal(limited.status,"cutoff");
  assert.equal(limited.report.baseline.replay,null);
  assert.equal(reverse.report.assessment.disposition,"no_baseline_violation");
  assert.equal(different.report.assessment.path.blocked_step.call,3);
  assert.equal(different.report.alternative.result.outcome,"violation");
  assert.equal(different.report.alternative.replay.calls,1);
  assert.equal(fairness.report.assessment.disposition,"excluded_by_fairness");
  assert.equal(fairness.report.alternative.result.outcome,"holds");
  assert.equal(shortReplay.kind,"cutoff");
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

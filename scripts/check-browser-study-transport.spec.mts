import assert from "node:assert/strict";
import playwright, {type Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckAllToolArguments} from "@workbench/check-all-tool-arguments";
import type {CheckRequest} from "@workbench/check-request";

const {expect, test} = playwright;
type BatchRequest = CheckAllToolArguments & {operation: "check_all"};
type SingleRequest = Extract<CheckRequest, {operation: "check"}>;

const request = {operation: "check_all", solver: "exhaustive", work_limit: "5000", share_safety: true,
  source: `model Counter {
    var done: Bool
    init { not done }
    action finish() when not done { done := true }
    invariant Pending = not done
    invariant WellTyped = done or not done
    scenario S {}
    check Pending in S
    check WellTyped in S
  }`} satisfies BatchRequest;

const policy = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; connect-src 'self'";

async function callTool(page: Page, input: BatchRequest | SingleRequest, mutation = "") {
  await page.route("**/study-transport-test", route => route.fulfill({
    body: "<!DOCTYPE html><title>Shared safety Tool Worker</title>",
    contentType: "text/html",
    headers: {"Content-Security-Policy": policy},
  }));
  await page.route("**/tool-worker.js", async route => {
    const original = await route.fetch();
    await route.fulfill({response: original, body: (await original.text()) + mutation,
      headers: {"Content-Type": "text/javascript", "Content-Security-Policy": policy}});
  });
  await page.goto("/study-transport-test");
  return page.evaluate(input => new Promise<unknown>((resolve, reject) => {
    const worker = new Worker("/tool-worker.js", {type: "module"});
    worker.onerror = event => { worker.terminate(); reject(new Error(event.message)); };
    worker.onmessage = ({data}: MessageEvent<unknown>) => { worker.terminate(); resolve(data); };
    worker.postMessage(input);
  }), input);
}

test("packaged tool Worker validates a real typed shared group", {tag: "@study-transport"}, async ({page}) => {
  const result = await callTool(page, request);
  expect(result).toMatchObject({
    status: "checked",
    shared_groups: "1",
    rows: [
      {query: {property: "Pending"}, report: {result: {verdict: "violation"}}},
      {query: {property: "WellTyped"}, report: {result: {verdict: "holds"}}},
    ],
  });
});

for (const limit of ["output_bytes", null]) {
  test(`packaged tool Worker handles ${limit ?? "ordinary"} cutoff without partial results`,
    {tag: "@study-transport"}, async ({page}) => {
      const error = {kind: "cutoff", message: "test allowance", span: null,
        ...(limit === null ? {} : {limit})};
      const result = await callTool(page, request, `
        const execute = WorkbenchSession.prototype.execute;
        WorkbenchSession.prototype.execute = function (text) {
          if (JSON.parse(text).operation === "study_safety_batch") {
            return JSON.stringify(${JSON.stringify({ok: false, error})});
          }
          return execute.call(this, text);
        };
      `);
      expect(result).toMatchObject(limit ? {status: "output_limit"} : {status: "diagnostic", kind: "cutoff"});
      assert.ok(typeof result === "object" && result !== null);
      expect("rows" in result ? result.rows : undefined).toBeUndefined();
    });
}

test("packaged tool Worker keeps compact checks with multi-megabyte artifacts",
  {tag: "@study-transport"}, async ({page}) => {
    const longAction = "a".repeat(220000);
    const source = "model Counter { enum Tick { T } var x: Seq<Tick, 40> init { x == [] } " +
      `action ${longAction}() when length(x) < 40 { x := append(x, T) } ` +
      "invariant Miss = not (length(x) == 40) scenario S {} check Miss in S }";
    const input = {operation: "check", source, scenario: "S", property: "Miss",
      options: {work_limit: "5000000", generation: "auto", execution: "auto"}} satisfies SingleRequest;
    const summary = await callTool(page, input);
    expect(summary).toMatchObject({status: "checked", outcome: "violation"});
    assert.ok(typeof summary === "object" && summary !== null);
    expect("trace" in summary ? summary.trace : undefined).toBeUndefined();
    const attachment = await callTool(page, {...input, include_trace: true});
    expect(attachment).toEqual({status: "output_limit"});
  });

import {expect, test} from "../crates/web/bridge/node_modules/@playwright/test/index.mjs";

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
  }`};

const policy = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; connect-src 'self'";

async function callTool(page, input, mutation = "") {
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
  return page.evaluate(input => new Promise((resolve, reject) => {
    const worker = new Worker("/tool-worker.js", {type: "module"});
    worker.onerror = event => { worker.terminate(); reject(new Error(event.message)); };
    worker.onmessage = ({data}) => { worker.terminate(); resolve(data); };
    worker.postMessage(input);
  }), input);
}

test("packaged tool Worker validates a real typed shared group", {tag: "@study-transport"}, async ({page}) => {
  const result = await callTool(page, request);
  expect(result.status).toBe("checked");
  expect(result.shared_groups).toBe("1");
  expect(result.rows.map(row => [row.query.property, row.report.result.verdict])).toEqual([
    ["Pending", "violation"], ["WellTyped", "holds"],
  ]);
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
      expect(result.status).toBe(limit ? "output_limit" : "diagnostic");
      expect(result.rows).toBeUndefined();
      if (!limit) expect(result.kind).toBe("cutoff");
    });
}

test("packaged tool Worker keeps compact checks with multi-megabyte artifacts",
  {tag: "@study-transport"}, async ({page}) => {
    const longAction = "a".repeat(220000);
    const source = "model Counter { enum Tick { T } var x: Seq<Tick, 40> init { x == [] } " +
      `action ${longAction}() when length(x) < 40 { x := append(x, T) } ` +
      "invariant Miss = not (length(x) == 40) scenario S {} check Miss in S }";
    const input = {operation: "check", source, scenario: "S", property: "Miss",
      options: {work_limit: "5000000", generation: "auto", execution: "auto"}};
    const summary = await callTool(page, input);
    expect(summary.status).toBe("checked");
    expect(summary.outcome).toBe("violation");
    expect(summary.trace).toBeUndefined();
    const attachment = await callTool(page, {...input, include_trace: true});
    expect(attachment).toEqual({status: "output_limit"});
  });

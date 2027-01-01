import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {ContrastRequest} from "@workbench/contrast-request";

type Selection = Pick<ContrastRequest, "property" | "mode" | "alternative"> & {scenario: ContrastRequest["baseline"]};

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  ready(page: Page, route?: string): Promise<void>;
  example(page: Page, name: string): Promise<void>;
  openSource(page: Page, source: string): Promise<void>;
  source(name: string): string;
  compare(page: Page, selection: Selection): Promise<void>;
  alterComparison(page: Page, change: string, workerSetup?: string): Promise<void>;
}

declare global {
  interface Window {
    swapPin?: string | null;
  }
}

export function registerContrastReceipts({test, expect, ready, example, openSource, source, compare, alterComparison}: Hooks) {
  test("unobserved comparison rejects a substituted legacy check", async ({page}) => {
    await page.context().route("**/pkg/engine-worker.js", async route => {
      const worker = await route.fetch();
      const script = await worker.text();
      const execute = "const response = session.execute(request.request);";
      expect(script).toContain(execute);
      await route.fulfill({response:worker,body:script.replace(execute,`
        const input = JSON.parse(request.request);
        let response = session.execute(request.request);
        if (input.operation === "contrast") {
          const raw = JSON.parse(session.execute(JSON.stringify({operation:"check",
            source:input.source,scenario:input.baseline,property:input.property,
            options:{work_limit:input.work_limit}})));
          if (!raw.ok || raw.report.outcome !== "violation") throw Error("Bad control");
          raw.report.expectation_note = "Expected holds · met";
          response = JSON.stringify(raw);
        }
      `)});
    });
    await ready(page);
    await example(page,"rollback");
    await page.getByText("Compare two scenarios",{exact:true}).click();
    await page.locator("#contrast-alternative").selectOption("fifo");
    await page.locator("#run-contrast").click();
    await expect(page.locator("#transport-status")).toContainText("comparison did not match");
    await expect(page.locator("#verdict, #query-expectation, #contrast-result")).toHaveCount(0);
  });

  test("fairness comparison rejects a satisfied rule substituted as the reason for exclusion", async ({page}) => {
    await alterComparison(page,"packet.report.assessment.fairness.rejected[0].occurrence_count = 1;");
    await ready(page);
    await example(page,"fair-lock");
    await page.locator("#compare-heading").click();
    await page.locator("#contrast-mode").selectOption("fairness");
    await page.locator("#contrast-alternative").selectOption("Strong");
    await page.locator("#run-contrast").click();
    await expect(page.locator("#transport-status")).toContainText("comparison did not match",{timeout:4000});
    await expect(page.locator("#contrast-result")).toHaveCount(0);
  });

  test("comparison rejects substituted blocked arguments without a state selection", async ({page}) => {
    await alterComparison(page, "packet.report.assessment.path.blocked_step.arguments = [];");
    await ready(page);
    await example(page,"rollback");
    await page.getByText("Compare two scenarios",{exact:true}).click();
    await page.locator("#contrast-alternative").selectOption("fifo");
    await page.locator("#run-contrast").click();
    await expect(page.locator("#transport-status")).toContainText("comparison did not match");
    await expect(page.locator("#contrast-result")).toHaveCount(0);
  });

  test("an omitted baseline never links to a blocked action", async ({page}) => {
    // Twenty singleton fields add no choices. Their labels in five concrete
    // states put the real baseline trace over the engine's 1 MiB inline cap.
    const padding = ["  enum Extra { E" + "x".repeat(12288) + " }",
      ...Array.from({length:20}, (_,i) => "  var tag" + i + ": Extra")].join("\n");
    await ready(page);
    await openSource(page, source("rollback").replace("  sig Device", padding + "\n  sig Device"));
    await compare(page, {scenario:"reorderable",property:"ConvergedWhenQuiescent",
      alternative:"fifo",mode:"behavior"});
    await expect(page.locator("#contrast-blocked")).toContainText("without the inline trace");
    await expect(page.locator("#contrast-blocked")).not.toContainText("deliver(");
    await expect(page.locator("#comparison-source")).toHaveCount(0);
    await expect(page.locator("#blocked-link")).toHaveCount(0);
  });

  test("failed contrast details cannot display a selected state", async ({page}) => {
    await alterComparison(page,`
      if (Object.hasOwn(input, "state")) {
        if (!packet.ok || !packet.report.selected_state) throw Error("Missing control state");
        packet.ok = false;
      }
    `);
    await ready(page);
    await example(page, "fair-lock");
    await compare(page, {
      scenario: "Weak", property: "NoStarvation", mode: "fairness", alternative: "Strong",
    });
    await page.locator("#contrast-inspect-state").click();
    await expect(page.locator("#transport-status")).toContainText("comparison did not match");
    await expect(page.locator("#contrast-state-detail")).toHaveCount(0);
  });

  test("pinned fairness comparison cannot substitute the opposite delivery policy", async ({page}) => {
    await alterComparison(page,`
      if (substitutePin !== undefined) {
        const opposite = JSON.parse(session.execute(JSON.stringify({...input, instance:substitutePin})));
        substitutePin = undefined;
        if (packet.report.alternative.result.outcome !== "holds" ||
            opposite.report.alternative.result.outcome !== "violation") throw Error("Bad control");
        packet.report.alternative.result = opposite.report.alternative.result;
      }
    `,`
      let substitutePin;
      const receive = self.onmessage;
      self.onmessage = event => {
        if (typeof event.data?.testSubstitutePin === "string") {
          substitutePin = event.data.testSubstitutePin;
          return;
        }
        return receive.call(self,event);
      };
    `);
    await page.addInitScript(`(() => {
      const send = Worker.prototype.postMessage;
      Worker.prototype.postMessage = function(packet,...args) {
        if (typeof packet === "string" && window.swapPin) {
          const envelope = JSON.parse(packet);
          const request = JSON.parse(envelope.request);
          if (request.operation === "contrast") {
            if (window.resultOnly) {
              // Only the instrumented Worker sees this test control. The
              // actual engine request keeps the production envelope.
              send.call(this,{testSubstitutePin:window.swapPin});
            } else {
              request.instance = window.swapPin;
              packet = JSON.stringify({...envelope,request:JSON.stringify(request)});
            }
          }
        }
        return send.call(this,packet,...args);
      };
    })();`);
    await ready(page);
    const policy = `model Delivery {
      const enabled: Bool
      var done: Bool
      init { not done }
      action deliver() when enabled and not done { done := true }
      temporal Progress = always(not done implies eventually(done))
      scenario Free {}
      scenario Weak extends Free { assume weak_fair(deliver()) }
      scenario On extends Free { bind enabled = true }
      scenario Off extends Free { bind enabled = false }
      check Progress in Free
      check Progress in Weak
      check Progress in On
      check Progress in Off
    }`;
    await openSource(page,policy);
    await page.locator("#scenario").selectOption("Off");
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    const downloaded = page.waitForEvent("download");
    await page.locator("#save-configuration").click();
    const off = await (await downloaded).path();
    await page.locator("#scenario").selectOption("On");
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await expect(page.locator("#stale-result")).toHaveCount(0);
    await page.locator("#use-configuration").click();
    await compare(page,{scenario:"Free",property:"Progress",mode:"fairness",alternative:"Weak"});
    await expect(page.locator("#contrast-alternative-verdict")).toContainText("Weak · holds");
    const {readFile} = await import("node:fs/promises");
    const pin = await readFile(off,"utf8");
    for (const resultOnly of [false, true]) {
      if (resultOnly) {
        await page.evaluate(() => {window.swapPin = null;});
        await page.locator("#run-contrast").click();
        await expect(page.locator("#contrast-alternative-verdict")).toContainText("Weak · holds");
      }
      await page.evaluate(values => Object.assign(window, values), {swapPin:pin, resultOnly});
      await page.locator("#run-contrast").click();
      await expect(page.locator("#transport-status")).toContainText("comparison did not match",{timeout:3000});
      await expect(page.locator("#contrast-alternative-verdict, #contrast-result")).toHaveCount(0);
    }
  });
}

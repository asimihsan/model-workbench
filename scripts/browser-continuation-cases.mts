import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {ContinuationRequest} from "@workbench/continuation-request";

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  ready(page: Page): Promise<void>;
  example(page: Page, id: string): Promise<void>;
  openSource(page: Page, source: string): Promise<void>;
  source(id: string): string;
  run(page: Page, outcome: string): Promise<void>;
}

export function registerContinuationCases({ test, expect, ready, example, openSource, source, run }: Hooks) {
  async function atAcceptance(page: Page) {
    const step = page.locator("#step-index");
    await step.fill("1");
    await step.press("Tab");
    await expect(page.locator("#continuation-heading")).toHaveText("Explore alternatives from state 1");
    await page.locator("#continuation-list").click();
    await expect(page.locator(".continuation-choices li")).toHaveCount(4);
  }

  test("order retry alternatives preserve the independent violating verdict and both replays", async ({ page }) => {
    await ready(page);
    await example(page, "order-delivery");
    await run(page, "violation");
    await atAcceptance(page);
    await expect(page.locator(".continuation-assumption")).toContainText("Weak fairness of retry(o)");
    await expect(page.locator(".continuation .bindings")).toContainText("parcel");

    const choices = page.locator(".continuation-choices");
    await choices.getByRole("button", { name: /attempt.*Delivered/ }).click();
    await expect(page.locator("#continuation-verdict")).toHaveAttribute("data-outcome", "discharged");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "violation");
    await choices.getByRole("button", { name: /attempt.*RetryQueued/ }).click();
    await expect(page.locator("#continuation-verdict")).toHaveAttribute("data-outcome", "no_fair_failure");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "violation");

    await choices.getByRole("button", { name: /attempt.*Forgotten/ }).click();
    await expect(page.locator("#continuation-verdict")).toHaveAttribute("data-outcome", "fair_failure");
    await page.locator("#continuation-replay-failure").click();
    await expect(page.locator("#continuation-replay-result")).toContainText("Replay validated");
    await expect(page.locator("#transport-status")).toContainText("continuation failure");
    await page.locator("#continuation-replay-original").click();
    await expect(page.locator("#continuation-replay-result")).toContainText("Replay validated");
    await expect(page.locator("#transport-status")).toContainText("original failure");

    await page.getByRole("button", { name: "Previous", exact: true }).click();
    await expect(page.locator("#continuation-heading")).toHaveText("Explore alternatives from state 0");
    await expect(page.locator("#continuation-verdict")).toHaveCount(0);
    await expect(page.locator(".continuation-choices")).toHaveCount(0);
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "violation");

    await page.locator("#scenario").selectOption("BestEffort");
    await run(page, "violation");
    await atAcceptance(page);
    await choices.getByRole("button", { name: /attempt.*RetryQueued/ }).click();
    await expect(page.locator("#continuation-verdict")).toHaveAttribute("data-outcome", "fair_failure");
  });

  test("continuation cancellation restarts the Worker and edited sources hide old evidence", async ({ page }) => {
    await page.addInitScript(() => {
      const post = Worker.prototype.postMessage;
      let held = false;
      let capped = false;
      Worker.prototype.postMessage = function (this: Worker, packet: unknown, ...args: unknown[]) {
        if (typeof packet === "string") {
          const envelope: unknown = JSON.parse(packet);
          if (typeof envelope === "object" && envelope !== null &&
              "request" in envelope && typeof envelope.request === "string") {
            const request: unknown = JSON.parse(envelope.request);
            if (typeof request === "object" && request !== null &&
                "operation" in request && request.operation === "continuation" &&
                "command" in request && typeof request.command === "object" && request.command !== null &&
                "kind" in request.command && request.command.kind === "check") {
              if (!held) {
                held = true;
                return;
              }
              if (!capped) {
                capped = true;
                const cap = {work_limit: "0"} satisfies Pick<ContinuationRequest, "work_limit">;
                packet = JSON.stringify({...envelope, request: JSON.stringify({...request, ...cap})});
              }
            }
          }
        }
        return Reflect.apply(post, this, [packet, ...args]);
      };
    });
    await ready(page);
    await example(page, "order-delivery");
    await run(page, "violation");
    await atAcceptance(page);
    const retry = page.locator(".continuation-choices").getByRole("button", { name: /attempt.*RetryQueued/ });
    await retry.click();
    await expect(page.locator("#cancel")).toBeEnabled();
    await page.locator("#cancel").click();
    await expect(page.locator("#transport-status")).toContainText("Cancelled");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "violation");
    await expect(page.locator("#stale-result")).toHaveCount(0);
    await retry.click();
    await expect(page.locator("#continuation-verdict")).toHaveAttribute("data-outcome", "cutoff");
    await retry.click();
    await expect(page.locator("#continuation-verdict")).toHaveAttribute("data-outcome", "no_fair_failure");
    await openSource(page, source("order-delivery") + "\n");
    await expect(page.locator("#stale-result")).toBeVisible();
    await expect(page.locator("#continuation-heading")).toHaveCount(0);
  });

  test("a longer choice list reports truncation and can be opened explicitly", async ({ page }) => {
    await ready(page);
    await openSource(page, source("order-delivery").replaceAll("scope Order = {parcel}", "scope Order = {parcel, crate}"));
    await page.locator("#scenario").selectOption("ScheduledRetry");
    await run(page, "violation");
    await atAcceptance(page);
    await expect(page.locator("#continuation-list-status")).toContainText("More alternatives");
    await page.locator("#continuation-list-more").click();
    await expect(page.locator(".continuation-choices li")).toHaveCount(5);
    await expect(page.locator("#continuation-list-status")).toHaveCount(0);
  });
}

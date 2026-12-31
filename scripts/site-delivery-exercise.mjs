import assert from "node:assert/strict";
import fs from "node:fs/promises";

// Reach the lesson through the transfer exercise, then follow its controls.
export async function investigateDelivery(page, expect, origin, mount) {
  await page.goto(origin + mount + "docs/retry-backlog-tutorial/");
  await page.locator("article").getByRole("link", {name: "Order delivery and retries", exact: true}).click();
  await expect(page).toHaveURL(origin + mount + "docs/models/order-delivery/");
  const lesson = page.url();
  const transfer = page.locator("article").getByRole("link",{name:"Open the order model",exact:true});

  await expect(page.locator("article details[open]")).toHaveCount(0);
  const answer = page.getByText("Check your reasoning about the worker");
  await expect(answer.locator("..").locator("p")).toBeHidden();
  await answer.press("Enter");
  await expect(answer.locator("..").locator("p")).toBeVisible();
  await page.locator("article").getByRole("link", {name: "Open Order delivery and retries", exact: true}).click();
  await expect(page.locator("#example")).toHaveValue("order-delivery");
  await expect(page.locator("#property")).toHaveValue("DeliveredAfterAcceptance");
  const verdict = page.locator("#verdict");
  const branch = page.locator("#continuation-verdict");
  const choices = page.locator(".continuation-choices");
  async function replayFailure() {
    await page.getByRole("button", {name: "Replay continuation failure"}).click();
    await expect(page.locator("#continuation-replay-result")).toContainText("Replay validated");
    await expect(page.locator("#transport-status")).toContainText("continuation failure");
  }
  for (const scenario of ["BestEffort", "ScheduledRetry", "NeverForget"]) {
    if (scenario === "ScheduledRetry") {
      await page.goto(origin + mount + "docs/garden-tutorial/");
      await page.locator("article").getByRole("link",{name:"Compare scheduling rules",exact:true}).click();
      await expect(page).toHaveURL(lesson);
      await page.goto(origin + mount + "docs/garden-tutorial/");
      await transfer.click();
      await expect(page.locator("#example")).toHaveValue("order-delivery");
      await expect(page.locator("#property")).toHaveValue("DeliveredAfterAcceptance");
    }
    await page.locator("#scenario").selectOption(scenario);
    await expect(branch).toHaveCount(0);
    if (scenario === "NeverForget") {
      await expect(page.locator("#pending-results")).toHaveCount(0);
      await page.locator("#run").click();
      await expect(verdict).toHaveAttribute("data-outcome", "holds");
    }
    if (scenario !== "BestEffort") {
      await page.getByRole("link",{name:"Coverage",exact:true}).click();
      await expect(page.locator("#branch-coverage-heading")).toHaveText("Response coverage");
      await page.locator("#run-coverage").click();
      const report=page.locator("#pending-results");
      await expect(report.locator("h3")).toHaveText("DeliveredAfterAcceptance in "+scenario);
      // The first attempt can deliver or queue. Only ScheduledRetry can forget.
      const canForget=scenario==="ScheduledRetry";
      const count=canForget ? 3 : 2;
      await expect(report).toContainText(canForget ? "Violation. Exploration stopped early." : "Holds. Exploration complete.");
      await expect(report.locator("li").filter({hasText:"attempt"})).toContainText(
        "Named edges "+count+" · While pending "+count+" · Resolved 1");
      await expect(report.locator("li").filter({hasText:"retry"})).toContainText(
        "Named edges 1 · While pending 1 · Resolved 1");
      if (scenario === "NeverForget") break;
      await page.getByRole("link",{name:"Query",exact:true}).click();
    }
    await page.locator("#run").click();
    await expect(verdict).toHaveAttribute("data-outcome", "violation");
    if (scenario === "ScheduledRetry") {
      await page.getByRole("button",{name:"View witness",exact:true}).click();
    }
    const step = page.locator("#step-index");
    const loop = page.locator("#lasso");
    await loop.getByRole("button", {name: "Go to loop start"}).click();
    await expect(step).toHaveValue("2");
    await loop.getByRole("button", {name: "Go to trigger"}).click();
    await expect(step).toHaveValue("1");
    await page.getByRole("button", {name: "List alternatives"}).click();
    await expect(choices.locator("li")).toHaveCount(4);
    await expect(choices).toContainText("Wait in this state");
    await expect(choices.getByRole("button", {name: /attempt.*Delivered/})).toBeVisible();
    await choices.getByRole("button", {name: /attempt.*RetryQueued/}).click();
    if (scenario === "BestEffort") {
      await expect(branch).toHaveAttribute("data-outcome", "fair_failure");
    } else {
      await expect(branch).toHaveAttribute("data-outcome", "no_fair_failure");
      await expect(verdict).toHaveAttribute("data-outcome", "violation");
      await choices.getByRole("button", {name: /attempt.*Forgotten/}).click();
      await expect(branch).toHaveAttribute("data-outcome", "fair_failure");
    }
    await replayFailure();
  }

  await page.goto(lesson);
  await page.locator("article").getByRole("link", {name: "compare two proposed repairs"}).click();
  await expect(page).toHaveURL(origin + mount + "docs/delivery-policy-tutorial/");
  await compareRepairs(page, expect);
}

async function compareRepairs(page, expect) {
  const article = page.locator("article");
  const lesson = page.url();
  const link = article.getByRole("link", {name: "Open the delivery comparison", exact: true});
  await expect(link).toBeVisible();
  const url = new URL("../../workbench/?example=delivery-policy", lesson);
  const [loaded] = await Promise.all([
    page.waitForResponse(new URL("examples/delivery-policy.model", url).href, {timeout: 15000}),
    link.click(),
  ]);
  await expect(page).toHaveURL(url.href);
  await expect(page.locator("#run")).toBeEnabled();
  await expect(page.locator("#example")).toHaveValue("delivery-policy");
  const source = await fs.readFile(new URL("../examples/delivery-policy/delivery.model", import.meta.url));
  assert.deepEqual(await loaded.body(), source);
  await expect(page.locator(".cm-content")).toContainText("model DeliveryProjections");
  await expect(page.locator("#scenario")).toHaveValue("Fifo");
  await expect(page.locator("#property")).toHaveValue("Delivered");
  await page.getByText("Compare two scenarios", {exact: true}).click();
  await page.locator("#contrast-mode").selectOption({label: "Behavior"});
  for (const [alternative, result] of [["Bypass", "holds in this finite scope"], ["BypassAndLoss", "violation found"]]) {
    await page.locator("#contrast-alternative").selectOption(alternative);
    await page.getByRole("button", {name: "Compare scenarios"}).click();
    await expect(page.locator("#contrast-alternative-verdict")).toHaveText(alternative + " · " + result);
    await expect(page.locator("#contrast-baseline-verdict")).toHaveText("Fifo · violation found");
    await expect(page.locator("#contrast-disposition")).toContainText("fairness assumptions exclude");
    if (alternative === "Bypass") {
      await expect(page.locator("#contrast-replay-alternative")).toHaveCount(0);
    }
  }
  for (const [side, policy] of [["baseline", "Fifo"], ["alternative", "BypassAndLoss"]]) {
    await page.getByRole("button", {name: "Replay " + side + " trace"}).click();
    await expect(page.locator("#contrast-replay-result")).toHaveText(policy + " · original trace replayed");
  }
  await page.locator("#scenario").selectOption("BypassAndLoss");
  await expect(page.locator("#property")).toHaveValue("Delivered");
  await page.locator("#run").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "violation");
  const step = page.locator("#step-index");
  await step.fill("1");
  await step.press("Tab");
  await expect(page.locator("#selected-step")).toContainText("1. lose()");
  await expect(page.locator(".witness > .bindings")).toContainText("Lost");
  await page.goto(lesson);
  const pending = page.waitForEvent("download");
  await article.getByRole("link", {name: "delivery model", exact: true}).click();
  const file = await pending;
  assert.equal(file.suggestedFilename(), "delivery.model");
  assert.deepEqual(await fs.readFile(await file.path()), source);
}

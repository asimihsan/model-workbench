// Reach the lesson through the transfer exercise, then follow its controls.
export async function investigateDelivery(page, expect, origin, mount) {
  await page.goto(origin + mount + "docs/retry-backlog-tutorial/");
  await page.locator("article").getByRole("link", {name: "Order delivery and retries", exact: true}).click();
  await expect(page).toHaveURL(origin + mount + "docs/models/order-delivery/");
  const answer = page.getByText("Check your reasoning about the worker");
  await expect(answer.locator("..").locator("p")).toBeHidden();
  await answer.press("Enter");
  await expect(answer.locator("..").locator("p")).toBeVisible();
  await page.locator("article").getByRole("link", {name: "Open Model Workbench", exact: true}).click();
  await page.locator("#example").selectOption("order-delivery");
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
    await page.locator("#scenario").selectOption(scenario);
    await expect(branch).toHaveCount(0);
    await page.locator("#run").click();
    if (scenario === "NeverForget") {
      await expect(verdict).toHaveAttribute("data-outcome", "holds");
      break;
    }
    await expect(verdict).toHaveAttribute("data-outcome", "violation");
    const step = page.locator("#step-index");
    await step.fill("1");
    await step.press("Tab");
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
}

// Inspect the transition itself. The same final state can hide an earlier write.
export async function investigateFence(page, expect) {
  await page.locator("article").getByRole("link", {name: "Open the browser workbench"}).click();
  await page.locator("#example").selectOption("fencing");
  await page.locator("#scenario").selectOption("Safe");
  await run(page, expect, "GrantAloneIsNotFence", "found");
  await run(page, expect, "GrantBlocksFirstOldWrite", "violation");
  const step = page.locator("#step-index");
  for (const [index, epoch] of [["3", "Zero"], ["4", "One"]]) {
    await step.fill(index);
    await step.press("Tab");
    await expect(page.locator("#selected-step")).toContainText(index + ". ");
    const state = page.locator(".witness details").filter({hasText: "Full state"});
    if (!(await state.locator("dl").isVisible())) await state.locator("summary").click();
    for (const [field, value] of [["lease", "New"], ["acknowledged", "Zero"], ["applied", epoch]]) {
      await expect(state.getByText(field, {exact: true}).locator("xpath=following-sibling::dd[1]")).toHaveText(value);
    }
  }
  await expect(page.locator("#selected-step")).toContainText("deliver(c=Alice)");
  await replay(page, expect);
  await run(page, expect, "NoStaleWrites", "holds");
  await page.locator("#scenario").selectOption("VolatileFence");
  await run(page, expect, "NoStaleWrites", "violation");
  await expect(page.locator("#step-index")).toHaveAttribute("max", "6");
  await replay(page, expect);
}

async function run(page, expect, property, expected) {
  await page.locator("#property").selectOption(property);
  await page.locator("#run").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", expected);
}

async function replay(page, expect) {
  await page.locator("#replay").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
}

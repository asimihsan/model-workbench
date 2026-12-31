import assert from "node:assert/strict";

export async function investigatePrintShop(page,expect,origin,mount) {
  await page.goto(origin+mount+"docs/models/print-shop/");
  const lab = page.locator("#print-lab");
  const run = lab.locator("#print-run");
  const status = lab.getByRole("status");
  const detail = lab.locator("#print-detail");
  const preview = page.locator(".page-copy details");
  await expect(run).toBeVisible();
  await run.evaluate(button=>{button.click();document.querySelector("#print-stop").click();});
  await expect(status).toHaveText("Cancelled.");
  await expect(run).toBeFocused();
  await run.press("Enter");
  await expect(status).toHaveText("Four checks complete. Two failures replayed.",{timeout:35000});
  await expect(detail).toBeFocused();
  const findings = [
    "Baseline · holds.",
    "Drop Warmup · violation. Replayed orderPoster → repeat this state forever.",
    "Drop BellHandling · holds.",
    "Drop LedgerInspection · violation. Replayed orderPoster → finishWarmup → missBell → repeat this state forever."
  ];
  await expect(detail.locator("li")).toHaveCount(4);
  await expect(detail.locator("li")).toContainText(findings);
  assert(await detail.evaluate(el=>el.scrollWidth<=el.clientWidth));
  for (const finding of findings) await expect(preview.locator("pre")).toContainText(finding);
  await expect(preview.locator("pre")).toContainText("Combinations remain untested.");
  // A stale model must clear both the visible results and their export.
  await page.route("**/examples/print-shop/print_shop.model",
    route=>route.fulfill({body:"model Changed {}"}),{times:1});
  await run.press("Enter");
  await expect(status).toContainText("Could not verify");
  await expect(detail).toBeHidden();
  await expect(detail).toHaveText("");
  await expect(preview).toBeHidden();
  await expect(preview.locator("pre")).toHaveText("");
}

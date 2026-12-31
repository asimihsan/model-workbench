import {refreshLessonSummaries} from "./site-lesson-receipts.mjs";
import assert from "node:assert/strict";

export async function investigatePrintShop(page,expect,origin,mount) {
  await page.goto(origin+mount+"docs/models/print-shop/");
  await page.getByRole("link",{name:"Try the scheduling exercise"}).click();
  await expect(page).toHaveURL(/#print-assumptions$/);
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
  await preview.locator("summary").click();
  await expect(preview.locator("pre")).toBeVisible();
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

  await page.evaluate(refreshLessonSummaries);
  // Corrupt only the reply delivered to the page after real worker replay.
  await page.evaluate(()=>{
    window.Worker = class extends Worker {
      constructor(...args) {
        super(...args);
        this.addEventListener("message",({data:{report}})=>{
          if (window.changed || report?.kind !== "replay") return;
          if (window.alter === "loop") report.lasso.loop_start = 0;
          if (window.alter === "work") report.work = "0";
          window.changed++;
        });
      }
    };
  });
  const accepted = [];
  for (const mutation of ["loop","work"]) {
    await page.evaluate(name=>{window.alter=name;window.changed=0;},mutation);
    await run.press("Enter");
    await expect(run).toBeEnabled({timeout:35000});
    assert.equal(await page.evaluate(()=>window.changed),1);
    if (!(await status.innerText()).includes("Could not verify")) accepted.push(mutation);
    else {
      await expect(detail).toBeHidden();
      await expect(preview.locator("pre")).toHaveText("");
    }
  }
  assert.deepEqual(accepted,[],"Presented inconsistent Print Shop replays: "+accepted);

  await page.getByRole("link",{name:"Open the scheduling check in Print Shop"}).click();
  await expect(page.locator("#scenario")).toHaveValue("RoutineInspection");
  await expect(page.locator("#property")).toHaveValue("AllOrdersPrinted");
  const nav = page.locator(".investigation-links");
  await nav.getByRole("link",{name:"Scheduling rules",exact:true}).press("Enter");
  // Check before the button click can scroll a hidden destination into view.
  const heading = page.locator("#relaxation-heading");
  await expect(heading).toBeFocused();
  await expect(heading).toBeInViewport();
  const top = await heading.evaluate(el=>el.getBoundingClientRect().top);
  const bottom = await nav.evaluate(el=>el.getBoundingClientRect().bottom);
  expect(top).toBeGreaterThanOrEqual(bottom);
  await page.locator("#relax-fairness").click();
  await expect(page.locator("#relaxation-results")).toContainText("Drop BellHandling · holds in this scope");
  // The lesson fragment must not change subsequent catalog selections.
  await page.locator("#example").selectOption("rollback");
  await expect(page.locator("#property")).not.toHaveValue("AllOrdersPrinted");
  await page.locator("#example").selectOption("print-shop");
  await expect(page.locator("#property")).toHaveValue("Recovered");
}

import {rejectUnboundLesson,refreshLessonSummaries} from "./site-lesson-receipts.mts";
import assert from "node:assert/strict";
export async function investigateBundle(page,expect) {
  await expect(page.locator("#can-you-reuse-a-trace-after-adding-a-release")).toHaveCount(1);
  const lab = page.locator("#bundle-lab");
  const status = lab.getByRole("status");
  const upgrade = lab.getByRole("button",{name:"Try an upgrade"});
  const rollback = lab.getByRole("button",{name:"Try a rollback"});
  const detail = lab.locator("#bundle-detail");
  await expect(upgrade).toBeVisible();
  await upgrade.evaluate(button=>{button.click();document.querySelector("#bundle-stop").click();});
  await expect(status).toHaveText("Cancelled.");
  await expect(upgrade).toBeFocused();
  await upgrade.press("Enter");
  await expect(status).toHaveText("Two new traces verified.",{timeout:32000});
  await expect(detail).toBeFocused();
  await expect(detail).toContainText("StaysAtV1 fails. Replay confirms upgrade() changes V1 → V2.");
  const preview = page.locator(".page-copy details");
  await expect(preview).toContainText("upgrade() changes V1 → V2");
  await rollback.evaluate(button=>{button.click();document.querySelector("#bundle-lab [data-entry=deployment]").focus();});
  await expect(detail).toContainText("StaysAtV2 fails.",{timeout:32000});
  await expect(upgrade).toBeFocused({timeout:1000});
  await expect(detail).toContainText("The old trace was rejected because its source digest differs.");
  await expect(detail).toContainText("A fresh trace confirms rollBack() changes V2 → V1.");
  await expect(preview).not.toContainText("StaysAtV1");
  await expect(preview).toContainText("StaysAtV2");
  assert(await lab.evaluate(node=>node.scrollWidth<=node.clientWidth+1));
  await rejectUnboundLesson(page,expect,upgrade,lab,detail);
  const path="**/examples/rollback/releases.bundle.json";
  await page.route(path,route=>route.fulfill({contentType:"application/json",body:"{}"}));
  try {
    await upgrade.evaluate(button=>{button.click();document.querySelector("#bundle-stop").focus();});
    await expect(status).toContainText("Unresolved");
    await expect(upgrade).toBeFocused({timeout:1000});
    await expect(detail).toBeHidden();
    await expect(preview).toBeHidden();
  } finally { await page.unroute(path); }
}

// A successful replay receipt for the right source can still be paired with
// the wrong displayed witness. Substitute the opposite action after replay.
export async function rejectSwappedBundleWitness(page,expect) {
  await page.evaluate(refreshLessonSummaries);
  const lab = page.locator("#bundle-lab");
  await page.evaluate(()=>{
    window.bundleMutations = 0;
    window.originalBundleWorker = window.Worker;
    window.Worker = class extends window.Worker {
      constructor(...args) {
        super(...args);
        this.addEventListener("message",({data})=>{
          if (data?.status === "valid_replay") {
            window.bundleMutations++;
            data.report.witness.steps[0].action = "rollBack";
          }
        });
      }
    };
  });
  try {
    await lab.getByRole("button",{name:"Try an upgrade"}).click();
    await expect(lab.getByRole("status")).not.toContainText("Checking",{timeout:32000});
    await expect(lab.getByRole("status")).toContainText("Unresolved",{timeout:500});
    assert.equal(await page.evaluate(()=>window.bundleMutations),1);
    await expect(lab.locator("#bundle-detail")).toBeHidden();
    await expect(page.locator(".page-copy details")).toBeHidden();
  } finally {
    await page.evaluate(()=>{ window.Worker=window.originalBundleWorker; delete window.originalBundleWorker; delete window.bundleMutations; });
  }
}

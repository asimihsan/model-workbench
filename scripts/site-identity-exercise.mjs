import assert from "node:assert/strict";
import fs from "node:fs/promises";

// Inspect the transition itself. The same final state can hide an earlier write.
export async function investigateFence(page, expect) {
  await page.locator("article").getByRole("link", {name: "Open the browser workbench"}).click();
  await expect(page.locator("#example")).toHaveValue("fencing");
  await page.locator("#scenario").selectOption("Safe");
  await run(page, expect, "GrantAloneIsNotFence", "found");
  await run(page, expect, "GrantBlocksFirstOldWrite", "violation");
  await inspectState(page, expect, "3", {lease: "New", acknowledged: "Zero", applied: "Zero"});
  await inspectState(page, expect, "4", {lease: "New", acknowledged: "Zero", applied: "One"});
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

export async function investigateInvitations(page, expect, origin, mount) {
  const article = page.locator("article");
  await page.goto(origin + mount + "docs/");
  await article.getByRole("link", {name: "Can a revoked invitation work again?"}).click();
  const url = origin + mount + "docs/invitation-tutorial/";
  await expect(page).toHaveURL(url);
  const pending = page.waitForEvent("download");
  await article.getByRole("link", {name: "invitation model"}).click();
  const download = await pending;
  const buffer = await fs.readFile(await download.path());
  assert.deepEqual(buffer, await fs.readFile(new URL("../examples/authorization-scale/invitation_reissue.model", import.meta.url)));
  await article.getByRole("link", {name: "browser workbench"}).click();
  await expect(page.locator("#run")).toBeEnabled();
  await page.locator("#source-file").setInputFiles({name: download.suggestedFilename(), buffer, mimeType: "text/plain"});
  await expect(page.locator(".cm-content")).toContainText("model InvitationReissue");
  const scenario = page.locator("#scenario");
  await scenario.selectOption("AccountMatch");
  await run(page, expect, "SomeInvitationWasPending", "holds");
  await run(page, expect, "OnlyPresentedPending", "violation");
  await inspectState(page, expect, "3", {oldToken: "Revoked", newToken: "Pending"});
  await inspectState(page, expect, "4", {oldToken: "Accepted", newToken: "Pending"});
  await expect(page.locator("#selected-step")).toContainText("presentOld()");
  await replay(page, expect);
  await scenario.selectOption("NoPendingCheck");
  await run(page, expect, "SomeInvitationWasPending", "violation");
  await inspectState(page, expect, "2", {oldToken: "Revoked", newToken: "Unissued"});
  await inspectState(page, expect, "3", {oldToken: "Accepted", newToken: "Unissued"});
  await replay(page, expect);
  for (const [policy, result] of [["AccountBlock", "unreachable"], ["Exact", "found"]]) {
    await scenario.selectOption(policy);
    await run(page, expect, "OnlyPresentedPending", "holds");
    await run(page, expect, "FreshApprovalAfterRevocation", result);
  }
  await inspectState(page, expect, "4", {oldToken: "Revoked", newToken: "Accepted"});
  await expect(page.locator("#selected-step")).toContainText("presentNew()");
  await replay(page, expect);
  await page.goto(url);
  await article.getByRole("link", {name: "investigate a delayed write"}).click();
  await expect(page).toHaveURL(origin + mount + "docs/fencing/");
}

async function inspectState(page, expect, index, fields) {
  const step = page.locator("#step-index");
  await step.fill(index);
  await step.press("Tab");
  await expect(page.locator("#selected-step")).toContainText(index + ". ");
  const state = page.locator(".witness details").filter({hasText: "Full state"});
  if (!(await state.locator("dl").isVisible())) await state.locator("summary").click();
  for (const [field, value] of Object.entries(fields)) {
    await expect(state.getByText(field, {exact: true}).locator("xpath=following-sibling::dd[1]")).toHaveText(value);
  }
}

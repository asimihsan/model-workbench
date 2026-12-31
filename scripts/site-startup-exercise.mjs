import assert from "node:assert/strict";
import fs from "node:fs/promises";

export async function authorStartup(page, expect) {
  const article = page.locator("article");
  const lesson = page.url();
  const link = article.getByRole("link", {name: "Open the two-service exercise", exact: true});
  await expect(link).toBeVisible();
  const url = new URL("../../workbench/?example=startup-pair", lesson);
  const [loaded] = await Promise.all([
    page.waitForResponse(new URL("examples/startup-pair.model", url).href, {timeout: 15000}),
    link.click(),
  ]);
  await expect(page).toHaveURL(url.href);
  await expect(page.locator("#run")).toBeEnabled();
  await expect(page.locator("#example")).toHaveValue("startup-pair");
  await expect(page.locator("#scenario")).toHaveValue("Pair");
  await expect(page.locator("#property")).toHaveValue("Ready");
  const buffer = await fs.readFile(new URL("../site/docs/startup-pair.model", import.meta.url));
  assert.deepEqual(await loaded.body(), buffer);
  const source = buffer.toString("utf8").replaceAll("\r\n", "\n");
  const editor = page.locator(".cm-content");
  await expect(editor).toContainText("model StartupPair");
  async function edit(text) {
    await editor.click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.insertText(text);
    await expect(page.locator(".source-size")).toHaveText(new RegExp("^" + Buffer.byteLength(text) + " / "));
    await expect(page.locator("#run")).toBeEnabled();
  }
  async function check(property, outcome, firstAction) {
    if (property) {
      await page.locator("#scenario").selectOption("Pair");
      await page.locator("#property").selectOption(property);
    }
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", outcome);
    if (firstAction) {
      await page.locator("#step-index").fill("1");
      await page.locator("#step-index").press("Tab");
      await expect(page.locator("#selected-step")).toContainText("1. " + firstAction + "()");
      await page.locator("#replay").click();
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
    }
  }
  await check(null, "violation", "startApi");
  const guard = "when not (Api in running)";
  const repaired = source.replace(guard, guard + " and Database in running");
  await edit(repaired);
  await check("Ready", "holds");
  await check("Serving", "found", "startDatabase");
  await edit(source.replace(guard, guard + " and false"));
  await check("Ready", "holds");
  await check("Serving", "unreachable");
  await edit(repaired.replace("  scenario Pair", "  invariant Reverse = Database in running implies Api in running\n  scenario Pair")
    .replace("  check Ready in Pair", "  check Ready in Pair\n  check Reverse in Pair"));
  await check("Reverse", "violation", "startDatabase");
  // Verify the optional offline copy independently after the entire exercise.
  await page.goto(lesson);
  await expect(article.getByRole("link", {name: "open a fresh copy", exact: true}))
    .toHaveAttribute("href", "../../workbench/?example=startup-pair");
  const pending = page.waitForEvent("download");
  await article.getByRole("link", {name: "the two-service model", exact: true}).click();
  assert.deepEqual(await fs.readFile(await (await pending).path()), buffer);
}

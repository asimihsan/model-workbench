import assert from "node:assert/strict";
import fs from "node:fs/promises";

export async function authorStartup(page, expect) {
  const article = page.locator("article");
  const pending = page.waitForEvent("download");
  await article.getByRole("link", {name: "the two-service model"}).click();
  const file = await pending;
  const buffer = await fs.readFile(await file.path());
  assert.deepEqual(buffer, await fs.readFile(new URL("../site/docs/startup-pair.model", import.meta.url)));
  const source = buffer.toString("utf8").replaceAll("\r\n", "\n");
  await article.getByRole("link", {name: "browser workbench", exact: true}).click();
  await expect(page.locator("#run")).toBeEnabled();
  await page.locator("#source-file").setInputFiles({name: "startup-pair.model", buffer, mimeType: "text/plain"});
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
    await page.locator("#scenario").selectOption("Pair");
    await page.locator("#property").selectOption(property);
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
  await check("Ready", "violation", "startApi");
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
}

import { checkReading } from "./site-reading.mjs";
import assert from "node:assert/strict";
import fs from "node:fs/promises";

export async function inspectInbox(page, expect, origin, mount) {
  await page.goto(origin + mount + "docs/recording-tutorial/");
  await checkReading(page, expect, "recording-tutorial");
  const article = page.locator("article");
  async function download(label, source, mimeType = "application/json") {
    const pending = page.waitForEvent("download");
    await article.getByRole("link", {name: label, exact: true}).click();
    const file = await pending;
    const buffer = await fs.readFile(await file.path());
    const name = file.suggestedFilename();
    assert.equal(name, source.split("/").at(-1));
    assert.deepEqual(buffer, await fs.readFile(new URL("../" + source, import.meta.url)));
    return {name, buffer, mimeType};
  }
  const model = await download("inbox model", "examples/durable-inbox/durable_inbox.model", "text/plain");
  const sample = "site/docs/inbox-sample/";
  const pairs = [];
  for (const id of ["a", "b", "c"]) {
    const recording = await download("Recording " + id.toUpperCase(), sample + id + ".recording.json");
    const report = await download("Report " + id.toUpperCase(), sample + id + ".check.json");
    pairs.push({recording, report});
  }
  await download("observation mapping", sample + "mapping.json");
  await article.getByRole("link", {name: "browser workbench", exact: true}).click();
  await expect(page.locator("#run")).toBeEnabled();
  await page.locator("#source-file").setInputFiles(model);
  await expect(page.locator("#property")).toHaveValue("AtMostOnce");
  const panel = page.getByRole("region", {name: "Implementation recording"});
  const next = panel.getByRole("button", {name: "Next observation"});
  async function load(index, message) {
    await page.locator("#conformance-recording-file").setInputFiles(pairs[index].recording);
    if (index) await expect(panel).toContainText("does not match the selected recording");
    await page.locator("#recording-check-file").setInputFiles(pairs[index].report);
    await expect(panel).toContainText(message);
  }
  await load(0, "Saved check found a mismatch at command 2");
  await expect(panel).toContainText("Observed reply · effect_committed");
  await expect(panel).toContainText("Expected reply · applied");
  await panel.getByRole("button", {name: "Previous observation"}).click();
  await expect(panel).toContainText("Command 1 · submit");
  await next.click();
  const pending = page.waitForEvent("download");
  await panel.getByRole("button", {name: "Save observations through mismatch"}).click();
  const original = JSON.parse(pairs[0].recording.buffer.toString());
  const saved = JSON.parse(await fs.readFile(await (await pending).path(), "utf8"));
  assert.deepEqual(saved, {...original, steps: original.steps.slice(0, 2)});
  for (const [index, steps, count, reply] of [
    [1, 7, "Once", "deduplicated"],
    [2, 5, "Repeated", "effect_committed"],
  ]) {
    await load(index, "Saved check matched " + steps + " commands");
    for (let i = 0; i < 5; i++) await next.click();
    await expect(panel).toContainText("Command 5 · deliver");
    await expect(panel).toContainText("Observed reply · " + reply);
    const applications = panel.locator("dt").filter({hasText: /^applications$/}).first();
    await expect(applications.locator("xpath=following-sibling::dd[1]")).toContainText("First: " + count);
  }
  await panel.getByRole("button", {name: "Use recorded configuration"}).click();
  await expect(page.locator("#scenario")).toHaveValue("Split");
  await expect(page.locator("#property")).toHaveValue("AtMostOnce");
  await expect(page.locator("#pin-status")).toContainText("The next check uses this exact assignment");
  await page.locator("#run").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "violation");
  await page.locator("#replay").click();
  await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
}

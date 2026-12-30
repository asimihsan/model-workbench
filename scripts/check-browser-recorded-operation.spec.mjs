import { expect, test } from "@playwright/test";
import { readFile } from "node:fs/promises";
import { join } from "node:path";

test("inspect the model actions within one recorded SQLite delivery", async ({ page }) => {
  const evidence = process.env.WORKBENCH_BROWSER_OPERATION_FIXTURE;
  test.skip(!evidence, "Supply the operation recordings from mise run conformance:inbox");
  await page.goto("?example=rollback");
  await expect(page.locator("#run")).toBeEnabled();

  const panel = page.getByRole("region", { name: "Implementation recording" });
  const next = panel.getByRole("button", { name: "Next observation" });
  const report = page.locator("#recording-check-file");
  const recording = page.locator("#conformance-recording-file");
  const fixture = (name, file) => join(evidence, name, file);
  async function open(name) {
    await recording.setInputFiles(fixture(name, "recording.json"));
    await report.setInputFiles(fixture(name, "check.json"));
  }

  await page.locator("#source-file").setInputFiles(fixture("complete", "inbox.model"));
  await expect(page.locator("#property")).toHaveValue("AtMostOnce");
  await open("complete");
  await expect(panel).toContainText("Saved check matched 2 commands");
  await next.click();
  await expect(panel).toContainText("Saved model path · submit");
  await expect(panel).not.toContainText("Saved model path · apply");
  await next.click();
  await expect(panel).toContainText("Command 2 · deliver");
  await expect(panel).toContainText("Observed reply · ack");
  await expect(panel.getByRole("heading", { name: /^Saved model path/ })).toHaveText([
    "Saved model path · apply", "Saved model path · recordMarker",
  ]);
  await expect(next).toBeDisabled();

  const stored = JSON.parse(await readFile(fixture("complete", "check.json"), "utf8"));
  stored.result.command_ends = [1, 2, 3];
  await report.setInputFiles({
    name: "bad-boundaries.check.json",
    mimeType: "application/json",
    buffer: Buffer.from(JSON.stringify(stored)),
  });
  await expect(panel).toContainText("The check outcome is inconsistent with the recorded steps.");

  await open("missing-marker");
  await expect(panel).toContainText("Saved check found a mismatch at command 2");
  await expect(panel).toContainText("Observed reply · ack");
  await expect(panel).toContainText("operation mapping");

  await open("interrupted");
  await expect(panel).toContainText("Saved check unresolved at position 2 · capture interrupted");
  await expect(panel).toContainText("Capture ended before the next command");

  await open("budget");
  await expect(panel).toContainText("Saved check unresolved at position 2 · verification limit reached");
  await expect(panel).toContainText("Command 2 · deliver");
});

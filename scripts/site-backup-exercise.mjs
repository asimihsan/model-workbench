import assert from "node:assert/strict";
import fs from "node:fs/promises";

export async function investigateBackup(page, expect, origin, mount) {
  const lesson = origin + mount + "docs/how-to/#check-an-early-drop-in-the-browser";
  const verdict = page.locator("#verdict");
  const scenario = page.locator("#scenario");
  const property = page.locator("#property");
  const work = page.getByLabel("Work limit", {exact: true});
  const run = page.getByRole("button", {name: "Run check", exact: true});
  const editor = page.locator(".cm-content");
  const exerciseLink = page.getByRole("link", {
    name: "Check whether a fault can happen before completion", exact: true,
  });

  async function openModel(label, name) {
    await page.goto(lesson);
    const exercise = page.locator("#check-an-early-drop-in-the-browser");
    const pending = page.waitForEvent("download");
    await exercise.getByRole("link", {name: label, exact: true}).click();
    const file = await pending;
    const source = await fs.readFile(await file.path());
    assert.deepEqual(source, await fs.readFile(new URL("../site/docs/" + name, import.meta.url)));
    const probes = await exercise.locator("pre").textContent();
    await exercise.getByRole("link", {name: "browser workbench", exact: true}).click();
    await expect(page).toHaveURL(origin + mount + "workbench/");
    await page.locator("#source-file").setInputFiles({name, buffer: source, mimeType: "text/plain"});
    await expect(editor).toContainText("model BackupUpload");
    await expect(run).toBeEnabled();
    return {source: source.toString("utf8"), probes};
  }

  async function edit(text) {
    await editor.click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.insertText(text);
    await page.getByRole("button", {name: "Refresh choices", exact: true}).click();
    await expect(run).toBeEnabled();
  }

  async function check(name, outcome) {
    await scenario.selectOption("Standard");
    await property.selectOption(name);
    await run.click();
    await expect(verdict).toHaveAttribute("data-outcome", outcome);
    await expect(page.locator(".result-body .query-kind")).toHaveText(name);
    await expect(page.locator("#stale-result")).toHaveCount(0);
  }

  async function step(index, action) {
    await page.locator("#step-index").fill(String(index));
    await page.locator("#step-index").press("Tab");
    await expect(page.locator("#selected-step")).toContainText(index + ". " + action + "()");
  }

  const starter = await openModel("the backup model", "backup-upload.model");
  await check("BackupFinishes", "holds");
  const nextTab = page.waitForEvent("popup");
  await exerciseLink.click();
  const guide = await nextTab;
  await expect(guide).toHaveURL(lesson);
  await expect(guide.getByRole("heading", {name: "Check an early drop in the browser", exact: true})).toBeVisible();
  await guide.close();
  await expect(editor).toContainText("model BackupUpload");

  const withProbes = starter.source.replace(/}\s*$/, starter.probes.trimEnd() + "\n}\n");
  await edit(withProbes);
  await expect(exerciseLink).toHaveCount(0);
  await check("EarlyDrop", "unreachable");
  await expect(exerciseLink).toHaveCount(0);
  await check("LateDrop", "found");
  await step(1, "upload");
  await step(2, "connectionDrops");
  await page.getByText("Advanced search options", {exact: true}).click();
  await work.fill("1");
  await check("EarlyDrop", "cutoff");
  await check("BackupFinishes", "cutoff");
  await expect(exerciseLink).toHaveCount(0);
  await work.fill("5000000");

  const early = withProbes.replace("when uploaded and not disconnected", "when not uploaded and not disconnected");
  assert.notEqual(early, withProbes);
  await edit(early);
  await check("EarlyDrop", "found");
  await check("BackupFinishes", "violation");
  await expect(exerciseLink).toHaveCount(0);
  await page.getByRole("button", {name: "Go to loop start", exact: true}).click();
  await expect(page.locator("#step-index")).toHaveValue("1");
  await expect(page.locator("#selected-step")).toContainText("1. connectionDrops()");
  await page.getByRole("button", {name: "Replay trace", exact: true}).click();
  await expect(verdict).toHaveAttribute("data-outcome", "valid_replay");

  await openModel("the reconnect model", "backup-reconnect.model");
  await check("BackupFinishes", "holds");
  await check("RecoveredAndUploaded", "found");
  await step(1, "connectionDrops");
  await step(2, "reconnect");
  await step(3, "upload");
}

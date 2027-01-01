import {getSiteAsset} from "./site-asset.mts";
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

  function exercise(tab) {
    return tab.locator("#check-an-early-drop-in-the-browser");
  }

  async function downloadModel(tab, label, name) {
    const pending = tab.waitForEvent("download");
    await exercise(tab).getByRole("link", {name: label, exact: true}).click();
    const file = await pending;
    const source = await fs.readFile(await file.path());
    assert.deepEqual(source, await fs.readFile(new URL("../site/docs/" + name, import.meta.url)));
    return {name, buffer: source, mimeType: "text/plain"};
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
    await expect(page.locator(".result-body .query-kind")).toHaveText(`${name} in Standard`);
    await expect(page.locator("#stale-result")).toHaveCount(0);
  }

  async function step(index, action) {
    await page.locator("#step-index").fill(String(index));
    await page.locator("#step-index").press("Tab");
    await expect(page.locator("#selected-step")).toContainText(index + ". " + action + "()");
  }

  await page.goto(lesson);
  const starter = await downloadModel(page, "the backup model", "backup-upload.model");
  const probes = await exercise(page).locator("pre").textContent();
  await exercise(page).getByRole("link", {name:"Open the original backup design"}).click();
  await expect(page).toHaveURL(origin + mount + "workbench/?example=backup-upload");
  const staged = await getSiteAsset(page.request,new URL("examples/" + starter.name, page.url()).href);
  assert.deepEqual(await staged.body(), starter.buffer);
  await expect(scenario).toHaveValue("Standard");
  await expect(property).toHaveValue("BackupFinishes");
  await expect(page).toHaveTitle("Backup · original — Model Workbench");
  await expect(editor).toContainText("model BackupUpload");
  await expect(run).toBeEnabled();
  await expect(page.locator("#example")).toHaveValue("backup-upload");
  await expect(property.locator('option[value="RecoveredAndUploaded"]')).toHaveCount(0);
  await expect(editor).toContainText("connectionDrops() when uploaded and not disconnected");
  await check("BackupFinishes", "holds");
  await page.getByRole("link",{name:"Inspect response coverage"}).click();
  await expect(page.locator("section[aria-labelledby=branch-coverage-heading]")).not.toContainText("Complete. Results apply");
  await page.locator("#run-coverage").click();
  await expect(page.locator("#pending-results")).toContainText("connectionDrops · Only observed outside a pending response");
  const nextTab = page.waitForEvent("popup");
  await exerciseLink.click();
  const guide = await nextTab;
  await expect(guide).toHaveURL(lesson);
  await expect(guide.getByRole("heading", {name: "Check an early drop in the browser", exact: true})).toBeVisible();
  await expect(editor).toContainText("model BackupUpload");

  const withProbes = starter.buffer.toString("utf8").replace(/}\s*$/, probes.trimEnd() + "\n}\n");
  await edit(withProbes);
  await expect(page).toHaveTitle("Your model — Model Workbench");
  await expect(exerciseLink).toHaveCount(0);
  await expect(page.locator("#pending-results")).toHaveCount(0);
  await check("EarlyDrop", "unreachable");
  await expect(exerciseLink).toHaveCount(0);
  await check("LateDrop", "found");
  await step(1, "upload");
  await step(2, "connectionDrops");
  await page.getByText("Advanced search options", {exact: true}).click();
  await work.fill("1");
  await check("EarlyDrop", "cutoff");
  await expect(page.locator("#evidence-interpretation")).toContainText("EarlyDrop remains unresolved");
  await check("BackupFinishes", "cutoff");
  await page.locator("#run-coverage").click();
  await expect(page.locator("#pending-results")).toContainText("Unknown. Exploration incomplete");
  await expect(page.locator("#pending-results")).not.toContainText("Only observed");
  await expect(exerciseLink).toHaveCount(0);
  await work.fill("5000000");

  const early = withProbes.replace("when uploaded and not disconnected", "when not uploaded and not disconnected");
  assert.notEqual(early, withProbes);
  await edit(early);
  await check("EarlyDrop", "found");
  await check("BackupFinishes", "violation");
  await page.locator("#run-coverage").click();
  await expect(page.locator("#pending-results")).toContainText("connectionDrops · Observed while a response was due");
  await expect(exerciseLink).toHaveCount(0);
  await page.getByRole("button", {name: "Go to loop start", exact: true}).click();
  await expect(page.locator("#step-index")).toHaveValue("1");
  await expect(page.locator("#selected-step")).toContainText("1. connectionDrops()");
  await page.getByRole("button", {name: "Verify by replay", exact: true}).click();
  await expect(page.locator(".replay-diagram")).toContainText("Replay verified");
  await expect(page.locator("#step-index")).toHaveValue("1");
  await expect(verdict).toHaveAttribute("data-outcome","violation");

  const repairQuery = property.locator('option[value="RecoveredAndUploaded"]');
  await expect(repairQuery).toHaveCount(0);
  const repair = await downloadModel(guide, "the reconnect model", "backup-reconnect.model");
  await exercise(guide).getByRole("link",{name:"open the repair", exact:true}).click();
  await expect(guide).toHaveURL(origin + mount + "workbench/?example=backup-reconnect");
  const repaired = await getSiteAsset(guide.request,new URL("examples/" + repair.name, guide.url()).href);
  assert.deepEqual(await repaired.body(), repair.buffer);
  await expect(guide.locator("#example")).toHaveValue("backup-reconnect");
  await expect(guide).toHaveTitle("Backup · reconnect — Model Workbench");
  await expect(guide.locator("#property")).toHaveValue("BackupFinishes");
  await expect(guide.locator('#property option[value="RecoveredAndUploaded"]')).toHaveCount(1);
  await guide.locator("#run").click();
  await expect(guide.locator("#verdict")).toHaveAttribute("data-outcome","holds");
  await guide.locator("#run-coverage").click();
  await expect(guide.locator("#pending-results")).toContainText("reconnect · Observed while a response was due");
  await guide.locator("#property").selectOption("RecoveredAndUploaded");
  await guide.locator("#run").click();
  await expect(guide.locator("#verdict")).toHaveAttribute("data-outcome","found");
  await expect(page.locator("#step-index")).toHaveValue("1");
  await expect(verdict).toHaveAttribute("data-outcome","violation");
  await guide.close();

  // Standalone replay remains an independent control after comparison.
  await page.getByRole("button", {name:"Replay trace",exact:true}).click();
  await expect(verdict).toHaveAttribute("data-outcome","valid_replay");

  // Keep the independent manual transfer control after the no-file journey.
  await page.goto(origin + mount + "workbench/");
  const sourceFile = page.getByLabel("Open model", {exact: true});
  await expect(sourceFile).toBeInViewport({ratio: 0.95});
  await sourceFile.focus();
  await expect(sourceFile).toBeFocused();
  const chooser = page.waitForEvent("filechooser", {timeout: 10000});
  await sourceFile.press("Space");
  await (await chooser).setFiles(starter);
  await expect(editor).toContainText("model BackupUpload");
  await expect(run).toBeEnabled();
  await check("BackupFinishes", "holds");
  await expect(repairQuery).toHaveCount(0);
  await sourceFile.setInputFiles(repair);
  await expect(page).toHaveURL(origin + mount + "workbench/");
  await expect(repairQuery).toHaveCount(1);
  await check("BackupFinishes", "holds");
  await check("RecoveredAndUploaded", "found");
  await step(1, "connectionDrops");
  await step(2, "reconnect");
  await step(3, "upload");
}

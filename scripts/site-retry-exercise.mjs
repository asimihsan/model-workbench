// Exercise the public downloads and compare both workers through the real UI.
import {getSiteAsset} from "./site-asset.mts";
import assert from "node:assert/strict";
import fs from "node:fs/promises";

export async function compareWorkers(page, expect) {
  const next = page.locator("#try-a-different-problem");
  await expect(next).toContainText("Would you deploy either one?");
  await expect(next).not.toContainText("finishes a request");
  await page.getByRole("link", {name: "Compare the workers", exact: true}).click();
  const exercise = page.locator("#compare-workers");
  await expect(exercise).toBeInViewport();
  const answer = exercise.locator("details").last();
  await expect(answer.locator("p").first()).toBeHidden();
  const original = await fs.readFile(new URL("../examples/retry-backlog/retry_backlog.model", import.meta.url), "utf8");
  const models = [];
  const exerciseSource = original.replace(/ expect (?:found|holds|violation)(?=\r?$)/gm, "");
  assert.notEqual(original, exerciseSource);
  for (const id of ["A", "B"]) {
    const pending = page.waitForEvent("download");
    await exercise.getByRole("link", {name: "Worker " + id, exact: true}).click();
    const file = await pending;
    const name = file.suggestedFilename();
    assert.equal(name, "worker-" + id.toLowerCase() + ".model");
    const buffer = await fs.readFile(await file.path());
    const text = buffer.toString("utf8");
    assert(!/\bexpect\b/.test(text), "Worker " + id + " reveals reference expectations");
    const label = "// Worker " + id + "\n";
    assert(text.startsWith(label));
    const body = text.slice(label.length);
    if (id === "A") {
      assert.equal(body, exerciseSource);
    } else {
      assert.notEqual(body, exerciseSource);
      assert.equal(body.replace("completed := completed", "completed := completed or head(queue) == Fresh"), exerciseSource);
    }
    models.push({name, buffer, mimeType: "text/plain"});
  }
  await answer.locator("summary").click();
  await expect(answer).toContainText("Both admission checks hold over ten states");
  const lesson = page.url();
  await exercise.getByRole("link", {name:"Open Worker A",exact:true}).click();
  await expect(page.locator("#run")).toBeEnabled();
  for (const [index, model] of models.entries()) {
    if (index === 1) await page.locator("#example").selectOption("worker-b");
    await expect(page.locator("#example")).toHaveValue(index === 0 ? "worker-a" : "worker-b");
    const path = new URL("examples/" + model.name, page.url());
    const response = await getSiteAsset(page.request,path.href);
    assert.deepEqual(await response.body(), model.buffer);
    assert.equal((model.buffer.toString().match(/^  (check|find) /gm) ?? []).length,7);
    // The two files have the same model name but distinct byte lengths.
    await expect(page.locator(".source-size")).toHaveText(new RegExp("^" + model.buffer.length + " / "));
    await expect(page.locator("#run")).toBeEnabled();
    await expect(page.locator(".cm-content")).toContainText(index === 0 ? "Worker A" : "Worker B");
    await expect(page.locator(".cm-content")).toContainText("model RetryBacklog");
    await expect(page.locator("#scenario")).toHaveValue("ReservedCapacity");
    await expect(page.locator("#property")).toHaveValue("CompletionRequiresAdmission");
    for (const [property, expected] of [
      ["CompletionRequiresAdmission", "holds"],
      ["FreshCompleted", index === 0 ? "found" : "unreachable"],
      ["FreshCompletes", index === 0 ? "holds" : "violation"],
    ]) {
      await page.locator("#property").selectOption(property);
      await page.locator("#run").click();
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", expected);
      if (property === "CompletionRequiresAdmission") {
        await expect(page.getByRole("link",{name:"Inspect branch coverage"})).toBeVisible();
      }
      if (property === "CompletionRequiresAdmission" || expected === "unreachable") {
        await expect(page.locator("#stat-states")).toHaveText("10");
      }
      if (expected === "violation") {
        const loop = page.locator("#lasso");
        await expect(loop).toContainText("trigger at state 5 · loop starts at state 5");
        await expect(loop.getByRole("button")).toHaveCount(1);
        await loop.getByRole("button", {name: "Go to loop start"}).click();
        await expect(page.locator("#step-index")).toHaveValue("5");
        await expect(page.locator("#selected-step")).toContainText("5. serve()");
        const state = page.locator(".witness details[open]").filter({hasText: "Full state"});
        for (const [name, value] of [["queue", "[]"], ["admitted", "true"], ["completed", "false"]]) {
          const field = state.getByText(name, {exact:true}).locator("xpath=following-sibling::dd[1]");
          await expect(field).toBeVisible();
          await expect(field).toHaveText(value);
        }
      } else {
        await expect(page.locator("#lasso")).toHaveCount(0);
      }
      if (expected === "violation" || expected === "found") {
        await page.locator("#replay").click();
        await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
      }
    }
  }
  await page.goto(lesson);
  await exercise.getByRole("link", {name:"open Worker B",exact:true}).click();
  await expect(page.locator("#example")).toHaveValue("worker-b");
  await expect(page.locator(".cm-content")).toContainText("Worker B");
  await expect(page.locator("#run")).toBeEnabled();
  await expect(page.locator("#scenario")).toHaveValue("ReservedCapacity");
  await expect(page.locator("#property")).toHaveValue("CompletionRequiresAdmission");
}

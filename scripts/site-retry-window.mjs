import {getSiteAsset} from "./site-asset.mts";
import {createHash} from "node:crypto";
import assert from "node:assert/strict";

export async function investigateRetry(page, expect, origin, mount) {
  const start = origin+mount+"docs/";
  const target = start+"built-in-functions/#retry-window";
  await page.goto(start);
  await page.locator("article").getByRole("link",{name:"Test a third queue slot",exact:true}).click();
  await expect(page).toHaveURL(target);
  const lab = page.locator("#retry-lab");
  const run = lab.getByRole("button",{name:"Check both retry policies"});
  const detail = lab.locator("#retry-result");
  const copy = page.locator("#retry-lab + .guided-copy");
  const status = lab.getByRole("status");
  const answer = page.locator("#retry-explanation");
  await expect(answer.locator("summary")).toBeVisible();
  await expect(answer.locator("p").first()).toBeHidden();
  await expect(run).toBeVisible();
  await run.evaluate(button=>{
    button.click();
    document.querySelector("#retry-stop").click();
  });
  await expect(status).toHaveText("Cancelled.");
  await expect(detail).toBeHidden();
  await expect(run).toBeFocused();
  await run.press("Enter");
  await expect(status).toHaveText("Five checks completed. Three steps replayed.");
  await expect(detail.locator("[tabindex]")).toBeFocused();
  await expect(detail).toContainText("Empty queue");
  const checks = detail.locator("ul li");
  await expect(checks.first()).toBeVisible();
  await expect(checks).toHaveText([
    "Requeue · NoEqualPair · holds",
    "Requeue · OnePendingCopy · violation",
    "KeepPosition · OnePendingCopy · holds",
    "Requeue · FrontIsPending · holds",
    "Requeue · AppendFits · holds",
  ]);
  const next = lab.getByRole("button",{name:"Next step"});
  const back = lab.getByRole("button",{name:"Previous step"});
  for (const [index,id] of ["A","B","A"].entries()) {
    await next.press("Enter");
    await expect(detail.locator("ol li")).toHaveCount(index+1);
    await expect(detail.locator("ol li").last()).toHaveText("Request "+id);
  }
  await expect(detail).toContainText("timeout(A)");
  await expect(detail).toContainText("Positions 1 and 3 both contain A");
  await expect(detail.locator("ol li strong")).toHaveText(["Request A","Request A"]);
  await expect(back).toBeFocused();
  await back.press("Enter");
  await expect(detail.locator("ol li")).toHaveText(["Request A","Request B"]);
  await expect(detail).toContainText("No duplicate yet");
  assert.ok(await lab.evaluate(el=>el.scrollWidth<=el.clientWidth));
  await answer.locator("summary").click();
  await expect(answer.locator("p").first()).toBeVisible();
  await expect(answer).toContainText("removeFirst(pending, r)");
  const samples = page.locator("#retry-window .highlight pre");
  await expect(samples).toHaveCount(2);
  for (const sample of await samples.all()) {
    const width = await sample.evaluate(el=>[el.scrollWidth,el.clientWidth]);
    assert.ok(width[1]>0 && width[0]<=width[1], "Queue invariant scrolls horizontally: "+width);
  }
  await copy.locator("summary").click();
  const preview = copy.locator("pre");
  await expect(preview).toContainText("Requeue · NoEqualPair · holds");
  await expect(preview).toContainText("Requeue · OnePendingCopy · violation");
  await expect(preview).toContainText("KeepPosition · OnePendingCopy · holds");
  await expect(preview).toContainText("timeout(A) → [A, B, A]");
  const resultOnly = copy.getByRole("button",{name:"Copy results only",exact:true});
  const results = await preview.textContent();
  const link = page.locator('a[download][href$="/retry_window.model"]');
  const url = new URL(await link.getAttribute("href"),page.url()).href;
  const model = await getSiteAsset(page.request,url);
  assert.ok(model.ok());
  const bytes = await model.body();
  assert.ok(results.includes(createHash("sha256").update(bytes).digest("hex")));
  // The wrapped snippets must remain the actual invariant declarations.
  const declarations = bytes.toString("utf8").split("invariant ").slice(1,3);
  const normalized = text=>text.trim().replace(/\s+/g," ").replace(/\( /g,"(");
  assert.deepEqual((await samples.allTextContents()).map(normalized),
    declarations.map(body=>normalized("invariant "+body)));
  assert.ok(results.includes("four requests, three slots"));
  assert.ok(results.length < 1024);
  assert.ok(results.includes("\n\n### Replayed violation · Requeue · OnePendingCopy\n\n    0. Initial state → []"));
  await page.evaluate(()=>Object.defineProperty(navigator,"clipboard",{configurable:true,value:{
    writeText:async text=>{ window.lastCopy = text; }
  }}));
  await resultOnly.press("Enter");
  await expect(copy).toContainText("Results copied.");
  assert.equal(await page.evaluate(()=>window.lastCopy),results);
  await copy.getByRole("button",{name:"Copy with guided results",exact:true}).press("Enter");
  const combined = await page.evaluate(()=>window.lastCopy);
  await page.getByRole("button",{name:"Copy to Markdown",exact:true}).press("Enter");
  const article = await page.evaluate(()=>window.lastCopy);
  assert.ok(article.startsWith("# Built-in types and functions") && !article.includes("## Retry Window results"));
  assert.equal(combined,article+results);
  await page.evaluate(()=>{navigator.clipboard.writeText = async ()=>{throw Error("No clipboard")};});
  await resultOnly.press("Enter");
  const manual = copy.locator("textarea");
  await expect(manual).toHaveValue(results);
  const change = async route=>{
    // A slow failure should not reclaim focus once the reader has moved on.
    await link.focus();
    await route.fulfill({body:"model Other {}"});
  };
  await page.route(url,change);
  try {
    await run.click();
    await expect(status).toContainText("Could not verify");
    await expect(detail).toBeHidden();
    await expect(checks).toHaveCount(0);
    await expect(link).toBeFocused();
    await expect(copy).toBeHidden();
    await expect(preview).toHaveText("");
    await expect(manual).toHaveValue("");
  } finally { await page.unroute(url,change); }
}

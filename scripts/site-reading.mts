import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";

// Independent fingerprints of the two source paragraphs and original PNG.
// Reflow is allowed. Changes to the wording or illustration require review.
const excerpts = {
  fencing: "11e50f4d9bd2f772decf5858b2743829d3ade9894f3d9e7eaf2d906e7f3e99b8",
  "recording-tutorial": "8d0beaec5e269ed9a164eb1dfa2adcc4461b318a3b463cb9719e746ee84dd5dc",
};
const digest = (bytes: string | Uint8Array) => createHash("sha256").update(bytes).digest("hex");
const paragraph = (text: string) => digest(text.trim().replace(/\s+/gu, " "));

// These are immutable localhost assets. Retry one reset of the HTTP
// connection while leaving response status and byte checks to the caller.
export function getReadingAsset(request: Page["request"], url: string) {
  return request.get(url,{maxRetries:1});
}

export async function checkReading(page: Page, expect: typeof playwright.expect, lesson: keyof typeof excerpts) {
  const expected = excerpts[lesson];
  const article = page.locator("article");
  // URL changes can precede the article body on a streamed page.
  await expect.poll(async () => {
    const blocks = await article.locator("blockquote").allTextContents();
    return blocks.some(text => paragraph(text) === expected);
  }).toBe(true);
  const notice = "© 2026 Martin Kleppmann and Chris Riccomini";
  await expect(article).toContainText(notice);
  const response = await getReadingAsset(page.request, new URL("index.md", page.url()).href);
  assert.equal(response.status(), 200);
  const md = await response.text();
  assert.ok(md.includes(notice));
  const quotes = md.match(/(?:^> .*\n)+/gm) ?? [];
  assert.ok(quotes.some(text => paragraph(text.replace(/^> /gm, "").replaceAll("*", "")) === expected));
  if (lesson !== "fencing") return;
  const image = article.locator('img[src$="/ddia_0906.png"]');
  await expect(image).toBeVisible();
  await expect(image).toHaveAttribute("alt", /token 34.*token 33/);
  await image.evaluate(element => (element as HTMLImageElement).decode());
  await expect(image).toHaveJSProperty("naturalWidth", 2814);
  await expect(image).toHaveJSProperty("naturalHeight", 999);
  const source = await image.getAttribute("src");
  assert(source, "Missing Fencing illustration source");
  await expect(article.locator("a").filter({has: page.locator('img[src$="/ddia_0906.png"]')})).toHaveAttribute("href", source);
  assert.ok(md.includes("](" + source + ")"));
  const file = await getReadingAsset(page.request, new URL(source, page.url()).href);
  assert.equal(file.headers()["content-type"], "image/png");
  assert.equal(digest(await file.body()), "a30dfc287e123d46416baab0b014ce0daeff191abb52990f07d0e684014cef0e");
}

import { createRequire } from "node:module";

const require = createRequire(new URL("../crates/web/bridge/package.json", import.meta.url));
const { test, expect } = require("@playwright/test");

// Hold the Rust edit debounce without affecting UI rendering, fetches, or Worker timers.
function holdEditDebounce(initiallyHeld) {
  const schedule = window.setTimeout.bind(window);
  const cancel = window.clearTimeout.bind(window);
  const held = new Map();
  const descriptions = [];
  const operations = [];
  let holding = initiallyHeld;
  window.setTimeout = (callback, delay, ...args) => {
    if (!holding || delay !== 500 || !new Error().stack?.includes("wasm")) {
      return schedule(callback, delay, ...args);
    }
    const id = schedule(() => {}, 60_000);
    held.set(id, () => callback(...args));
    return id;
  };
  window.clearTimeout = (id) => {
    held.delete(id);
    cancel(id);
  };
  const post = Worker.prototype.postMessage;
  Worker.prototype.postMessage = function (message, ...args) {
    if (typeof message === "string") {
      const request = JSON.parse(JSON.parse(message).request);
      operations.push(request.operation);
      if (request.operation === "describe") descriptions.push(request.source);
    }
    return post.call(this, message, ...args);
  };
  window.choiceRefresh = {
    hold() { holding = true; },
    held: () => held.size,
    sources: () => [...descriptions],
    operations: () => [...operations],
    release() {
      for (const [id, callback] of held) {
        held.delete(id);
        cancel(id);
        callback();
      }
    },
  };
}

test("catalog and exact local source populate choices without waiting for typing", async ({ page }) => {
  await page.addInitScript(holdEditDebounce, true);
  await page.goto("?example=order-delivery");
  await expect(page.locator("#example")).toHaveValue("order-delivery");
  await expect(page.locator("#run")).toBeEnabled();
  const before = await page.evaluate(() => window.choiceRefresh.sources());
  expect(before).toHaveLength(1);
  expect(await page.evaluate(() => window.choiceRefresh.held())).toBe(0);

  const uploaded = "model Uploaded {\r\n predicate Valid = true\r\n scenario Imported {}\r\n find instance Valid in Imported\r\n}\r\n";
  await page.locator("#source-file").setInputFiles({
    name: "test.model", mimeType: "text/plain", buffer: Buffer.from(uploaded),
  });
  await expect(page.locator("#scenario")).toHaveValue("Imported");
  await expect(page.locator("#property")).toHaveValue("Valid");
  await expect(page.locator("#run")).toBeEnabled();
  expect(await page.evaluate(() => window.choiceRefresh.sources())).toEqual([...before, uploaded]);
  expect(await page.evaluate(() => window.choiceRefresh.operations())).toEqual(["describe", "describe"]);
  expect(await page.evaluate(() => window.choiceRefresh.held())).toBe(0);
});

test("typing requests one description for the final source after the debounce", async ({ page }) => {
  await page.addInitScript(holdEditDebounce, false);
  await page.goto("?example=order-delivery");
  await expect(page.locator("#run")).toBeEnabled();
  const [initial] = await page.evaluate(() => window.choiceRefresh.sources());
  await page.evaluate(() => window.choiceRefresh.hold());
  const editor = page.locator(".cm-content");
  await editor.press("Control+End");
  await page.keyboard.insertText("\n// first edit");
  await expect.poll(() => page.evaluate(() => window.choiceRefresh.held())).toBe(1);
  await page.keyboard.insertText("\n// second edit");
  await expect(page.locator(".cm-content")).toContainText("// second edit");
  await expect.poll(() => page.evaluate(() => window.choiceRefresh.held())).toBe(1);
  expect(await page.evaluate(() => window.choiceRefresh.sources())).toEqual([initial]);
  await expect(page.locator("#run")).toBeDisabled();
  await page.evaluate(() => window.choiceRefresh.release());
  await expect(page.locator("#run")).toBeEnabled();
  const descriptions = await page.evaluate(() => window.choiceRefresh.sources());
  expect(descriptions).toHaveLength(2);
  expect(descriptions[0]).toBe(initial);
  expect(descriptions[1].trimEnd()).toBe(`${initial.trimEnd()}\n// first edit\n// second edit`);
});

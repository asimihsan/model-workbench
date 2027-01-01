// Capture served bytes, not identities inferred from a later build.
import {createHash} from "node:crypto";
import {readFileSync} from "node:fs";
import {createRequire} from "node:module";
import type {Browser, Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";

const require = createRequire(new URL("../crates/web/bridge/package.json", import.meta.url));

function sha256(bytes: Uint8Array): string {
  return createHash("sha256").update(bytes).digest("hex");
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

async function buildIdentity(page: Page, variant: string, prefix: string) {
  const response = await page.request.get(`${prefix}/build.json`);
  if (!response.ok()) throw new Error(`Missing ${variant} build identity: ${response.status()}`);
  const build: unknown = await response.json();
  if (!isRecord(build) || build["schema_version"] !== 1 ||
      typeof build["revision"] !== "string" || typeof build["working_copy_dirty"] !== "boolean" ||
      !isRecord(build["artifacts_sha256"])) {
    throw new Error("Unsupported browser build identity");
  }
  const artifacts: Record<string, string> = {};
  for (const name of ["pkg/engine-worker.js", "pkg/engine.js", "pkg/engine_bg.wasm"]) {
    const asset = await page.request.get(`${prefix}/${name}`);
    if (!asset.ok()) throw new Error(`Missing ${variant} ${name}: ${asset.status()}`);
    const actual = sha256(await asset.body());
    if (actual !== build["artifacts_sha256"][name]) throw new Error(`Changed ${variant} ${name}`);
    artifacts[name] = actual;
  }
  return {revision: build["revision"], working_copy_dirty: build["working_copy_dirty"], artifacts_sha256: artifacts};
}

export async function browserBenchmarkIdentity(page: Page, browser: Browser) {
  const builds = {
    baseline: await buildIdentity(page, "baseline", "/baseline"),
    candidate: await buildIdentity(page, "candidate", ""),
  };
  const harness: Record<string, string> = {};
  for (const name of ["check-browser-workbench.spec.mjs", "browser-worker-benchmark-cases.mts",
    "browser_benchmark_identity.mts"]) {
    harness[name] = sha256(readFileSync(new URL(name, import.meta.url)));
  }
  const playwright: unknown = require("@playwright/test/package.json");
  if (!isRecord(playwright) || typeof playwright["version"] !== "string") {
    throw new Error("Missing Playwright version");
  }
  return {browser: browser.browserType().name(), browser_version: browser.version(),
    playwright_version: playwright["version"], node_version: process.version, harness_sha256: harness, builds};
}

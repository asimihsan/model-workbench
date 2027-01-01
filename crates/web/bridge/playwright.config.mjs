import { defineConfig, devices } from "@playwright/test";
const external = process.env.WORKBENCH_BROWSER_BASE_URL;
const port = process.env.WORKBENCH_WEB_PORT || "4791";
const output = process.env.WORKBENCH_EXPECT_OWNED_SOLVER === "0"
  ? "../../../target/browser-without-owned" : "../../../target/browser";
export default defineConfig({
  testDir: "../../../scripts",
  testMatch: [
    "check-browser-workbench.spec.mjs", "check-browser-source-load.spec.mts",
    "check-browser-recorded-operation.spec.mts", "check-browser-worker-transport.spec.mts",
    "check-browser-study-transport.spec.mts",
  ],
  timeout: 60_000,
  expect: { timeout: 15_000 },
  fullyParallel: false,
  workers: 2,
  forbidOnly: Boolean(process.env.CI),
  retries: 0,
  outputDir: `${output}-artifacts`,
  reporter: [["list"], ["json", { outputFile: `${output}-results.json` }]],
  use: { baseURL: external || `http://127.0.0.1:${port}`, screenshot: "only-on-failure", trace: "retain-on-failure" },
  projects: [
    { name: "chromium", use: { ...devices["Desktop Chrome"] } },
    { name: "webkit", use: { ...devices["Desktop Safari"] } },
  ],
  webServer: external ? undefined : { command: "node ../../../scripts/check-browser-server.mjs", url: `http://127.0.0.1:${port}`, reuseExistingServer: false, timeout: 15_000, env: { WORKBENCH_WEB_PORT:port } },
});

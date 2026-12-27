export function registerResultCases({test, expect, ready, example, run}) {
  test("unsupported check outcomes hide evidence and unavailable stats stay distinct from zero", async ({page}) => {
    await page.context().route("**/pkg/engine-worker.js", async (route) => {
      const response = await route.fetch();
      const original = await response.text();
      const sender = "const send = (message) => self.postMessage(JSON.stringify(message));";
      expect(original).toContain(sender);
      await route.fulfill({
        response,
        body: original.replace(sender, `
          let checkCount = 0;
          const send = (message) => {
            if (message.type === "result") {
              const envelope = JSON.parse(message.response);
              if (envelope.report?.kind === "check") {
              switch (checkCount++) {
                case 0: envelope.report.outcome = "future_solver_cutoff"; break;
                case 1: envelope.report.outcome = { holds: null }; break;
                case 2: delete envelope.ok; break;
                case 3:
                  envelope.ok = false;
                  envelope.error = { kind: "input", message: "Injected diagnostic" };
                  break;
                default:
                  delete envelope.report.stats.states;
                  envelope.report.stats.work = "0";
                }
                message.response = JSON.stringify(envelope);
              }
            }
            self.postMessage(JSON.stringify(message));
          };
        `),
      });
    });
    await ready(page);
    await example(page, "rollback");
    for (const message of ["cannot interpret", "cannot interpret", "cannot interpret", "Injected diagnostic"]) {
      await page.locator("#run").click();
      await expect(page.locator("#run")).toBeEnabled();
      await expect(page.locator("#engine-error")).toContainText(message);
      await expect(page.locator("#verdict")).toHaveCount(0);
      await expect(page.locator(".witness")).toHaveCount(0);
      await expect(page.locator("#replay")).toBeDisabled();
      await expect(page.locator("#save-trace")).toBeDisabled();
      await expect(page.locator("#save-configuration")).toBeDisabled();
      await expect(page.locator("#transport-status")).toContainText("diagnostic");
    }

    await run(page, "violation");
    await expect(page.locator("#stat-work")).toHaveText("0");
    await expect(page.locator("#stat-states")).toHaveText("Unavailable");
  });
}

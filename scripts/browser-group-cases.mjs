export function registerGroupCases({test, expect, ready, example, advance}) {
  async function open(page) {
    await ready(page);
    await example(page, "rollback");
    const panel = page.locator("#group-checks");
    await panel.locator("summary").click();
    return panel;
  }
  test("group of checks preserves declaration order, selection and concrete replay", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    const panel = await open(page);
    const rows = panel.locator("li");
    await panel.getByText("All declared checks").click();
    const expected = [
      "fifo · Quiescent — Reachable state found",
      "reorderable · Quiescent — Reachable state found",
      "fifo · ConvergedWhenQuiescent — Holds in this finite scope",
      "reorderable · ConvergedWhenQuiescent — Violation found",
    ];
    await expect(rows).toContainText(expected);
    await panel.getByText("This scenario").click();
    await expect(rows).toHaveCount(2);
    await expect(rows).toContainText([expected[1],expected[3]]);
    await panel.getByText("This property across scenarios").click();
    await expect(rows).toContainText(expected.slice(2));
    await rows.last().getByRole("button").click();
    await expect(rows).toHaveCount(0);
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
  });
  test("group of checks reports incomplete searches and clears stale results", async ({page}) => {
    const panel = await open(page);
    await advance(page);
    await page.locator("#work-limit").fill("0");
    await panel.getByText("All declared checks").click();
    await expect(panel.locator("li")).toHaveCount(4);
    await expect(panel.locator("li")).toContainText(Array(4).fill("Cutoff"));
    await page.locator("#work-limit").fill("5000001");
    await expect(panel.locator("li")).toHaveCount(0);
    await panel.getByText("All declared checks").click();
    await expect(page.locator("#transport-status")).toContainText("at most 5000000");
  });
  for (const interrupt of ["cancel","swap"]) {
    test("group of checks discards partial results on " + interrupt, async ({page}) => {
      await page.addInitScript((interrupt) => {
        const send = Worker.prototype.postMessage;
        let count = 0;
        Worker.prototype.postMessage = function(packet,...rest) {
          if (typeof packet === "string") {
            const envelope = JSON.parse(packet);
            if (envelope.request?.includes('"check_verified"') && ++count === 2) {
              if (interrupt === "cancel") return;
              const request = JSON.parse(envelope.request);
              request.scenario = "fifo";
              envelope.request = JSON.stringify(request);
              packet = JSON.stringify(envelope);
            }
          }
          return send.call(this,packet,...rest);
        };
      }, interrupt);
      const panel = await open(page);
      await panel.getByText("All declared checks").click();
      const status = page.locator("#transport-status");
      if (interrupt === "cancel") {
        await expect(status).toContainText("Checking 2 of 4");
        await page.locator("#cancel").click();
        await expect(status).toContainText("Cancelled");
      } else {
        await expect(status).toContainText("Invalid group response");
      }
      await expect(panel.locator("li")).toHaveCount(0);
      await panel.getByText("All declared checks").click();
      await expect(panel.locator("li")).toHaveCount(4);
    });
  }
}

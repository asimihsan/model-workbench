import {registerComparisonSource} from "./browser-comparison-source.mjs";
import { registerEditorCases } from "./browser-editor-cases.mjs";
// The UI sends comparison, detail, and replay through the real Worker.
import { readFileSync } from "node:fs";

const deliveryModel = new URL("../examples/delivery-policy/delivery.model", import.meta.url);

export function registerContrastCases({ test, expect, ready, example, openSource, source }) {
  registerComparisonSource({test,expect,ready,alterComparison});
  test("Compare explains separate backup models without replacing the current evidence", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page, "/?example=backup-upload");
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "holds");
    await page.locator("#run-coverage").click();
    await expect(page.locator("#pending-results")).toContainText("Exploration complete");
    const shortcut = page.getByRole("navigation",{name:"Investigation"}).getByRole("link",{name:"Compare",exact:true});
    await shortcut.focus();
    await page.keyboard.press("Enter");
    const panel = page.locator("#compare-panel");
    await expect(panel).toContainText("separate models", {timeout:3000});
    await expect(panel.locator("#contrast-alternative")).toBeDisabled();
    await expect(panel.locator("#contrast-mode")).toBeDisabled();
    const opened = page.waitForEvent("popup");
    await panel.getByRole("link",{name:"Open the reconnect design in a new tab"}).click();
    const other = await opened;
    await expect(other.locator("#example")).toHaveValue("backup-reconnect");
    await other.getByRole("link",{name:"Compare",exact:true}).click();
    await expect(other.locator("#compare-panel a")).toHaveAttribute("href","?example=backup-upload");
    await other.close();
    await expect(page.locator("#stale-result")).toHaveCount(0);
    await expect(page.locator("#pending-results")).toContainText("Exploration complete");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","holds");
    await openSource(page, source("rollback"));
    await expect(panel.getByRole("link")).toHaveCount(0);
    await page.locator("#scenario").selectOption("fifo");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    await page.locator("#contrast-mode").selectOption("fairness");
    await expect(panel).toContainText("Switch to Behavior");
    await page.locator("#contrast-mode").selectOption("behavior");
    await expect(panel.locator("#contrast-alternative")).toBeEnabled();
    await expect(panel).not.toContainText("Switch to Behavior");
  });

  test("unobserved comparison rejects a substituted legacy check", async ({page}) => {
    await page.context().route("**/pkg/engine-worker.js", async route => {
      const worker = await route.fetch();
      const script = await worker.text();
      const execute = "const response = session.execute(request.request);";
      expect(script).toContain(execute);
      await route.fulfill({response:worker,body:script.replace(execute,`
        const input = JSON.parse(request.request);
        let response = session.execute(request.request);
        if (input.operation === "contrast") {
          const raw = JSON.parse(session.execute(JSON.stringify({operation:"check",
            source:input.source,scenario:input.baseline,property:input.property,
            options:{work_limit:input.work_limit}})));
          if (!raw.ok || raw.report.outcome !== "violation") throw Error("Bad control");
          raw.report.expectation_note = "Expected holds · met";
          response = JSON.stringify(raw);
        }
      `)});
    });
    await ready(page);
    await example(page,"rollback");
    await page.getByText("Compare two scenarios",{exact:true}).click();
    await page.locator("#contrast-alternative").selectOption("fifo");
    await page.locator("#run-contrast").click();
    await expect(page.locator("#transport-status")).toContainText("comparison did not match");
    await expect(page.locator("#verdict, #query-expectation, #contrast-result")).toHaveCount(0);
  });

  async function alterComparison(page, change, workerSetup = "") {
    await page.context().route("**/pkg/engine-worker.js", async route => {
      const worker = await route.fetch();
      const script = await worker.text();
      const execute = "const response = session.execute(request.request);";
      expect(script).toContain(execute);
      await route.fulfill({response:worker,body:script.replace(execute,`
        const input = JSON.parse(request.request);
        let response = session.execute(request.request);
        if (input.operation === "contrast") {
          const packet = JSON.parse(response);
          ${change}
          response = JSON.stringify(packet);
        }
      `) + workerSetup});
    });
  }

  test("fairness comparison rejects a satisfied rule substituted as the reason for exclusion", async ({page}) => {
    await alterComparison(page,"packet.report.assessment.fairness.rejected[0].occurrence_count = 1;");
    await ready(page);
    await example(page,"fair-lock");
    await page.locator("#compare-heading").click();
    await page.locator("#contrast-mode").selectOption("fairness");
    await page.locator("#contrast-alternative").selectOption("Strong");
    await page.locator("#run-contrast").click();
    await expect(page.locator("#transport-status")).toContainText("comparison did not match",{timeout:4000});
    await expect(page.locator("#contrast-result")).toHaveCount(0);
  });

  test("comparison rejects substituted blocked arguments without a state selection", async ({page}) => {
    await alterComparison(page, "packet.report.assessment.path.blocked_step.arguments = [];");
    await ready(page);
    await example(page,"rollback");
    await page.getByText("Compare two scenarios",{exact:true}).click();
    await page.locator("#contrast-alternative").selectOption("fifo");
    await page.locator("#run-contrast").click();
    await expect(page.locator("#transport-status")).toContainText("comparison did not match");
    await expect(page.locator("#contrast-result")).toHaveCount(0);
  });

  test("an omitted baseline never links to a blocked action", async ({page}) => {
    // Twenty singleton fields add no choices. Their labels in five concrete
    // states put the real baseline trace over the engine's 1 MiB inline cap.
    const padding = ["  enum Extra { E" + "x".repeat(12288) + " }",
      ...Array.from({length:20}, (_,i) => "  var tag" + i + ": Extra")].join("\n");
    await ready(page);
    await openSource(page, source("rollback").replace("  sig Device", padding + "\n  sig Device"));
    await compare(page, {scenario:"reorderable",property:"ConvergedWhenQuiescent",
      alternative:"fifo",mode:"behavior"});
    await expect(page.locator("#contrast-blocked")).toContainText("without the inline trace");
    await expect(page.locator("#contrast-blocked")).not.toContainText("deliver(");
    await expect(page.locator("#comparison-source")).toHaveCount(0);
    await expect(page.locator("#blocked-link")).toHaveCount(0);
  });

  test("failed contrast details cannot display a selected state", async ({page}) => {
    await alterComparison(page,`
      if (Object.hasOwn(input, "state")) {
        if (!packet.ok || !packet.report.selected_state) throw Error("Missing control state");
        packet.ok = false;
      }
    `);
    await ready(page);
    await example(page, "fair-lock");
    await compare(page, {
      scenario: "Weak", property: "NoStarvation", mode: "fairness", alternative: "Strong",
    });
    await page.locator("#contrast-inspect-state").click();
    await expect(page.locator("#transport-status")).toContainText("comparison did not match");
    await expect(page.locator("#contrast-state-detail")).toHaveCount(0);
  });

  test("pinned fairness comparison cannot substitute the opposite delivery policy", async ({page}) => {
    await alterComparison(page,`
      if (substitutePin !== undefined) {
        const opposite = JSON.parse(session.execute(JSON.stringify({...input, instance:substitutePin})));
        substitutePin = undefined;
        if (packet.report.alternative.result.outcome !== "holds" ||
            opposite.report.alternative.result.outcome !== "violation") throw Error("Bad control");
        packet.report.alternative.result = opposite.report.alternative.result;
      }
    `,`
      let substitutePin;
      const receive = self.onmessage;
      self.onmessage = event => {
        if (typeof event.data?.testSubstitutePin === "string") {
          substitutePin = event.data.testSubstitutePin;
          return;
        }
        return receive.call(self,event);
      };
    `);
    await page.addInitScript(() => {
      const send = Worker.prototype.postMessage;
      Worker.prototype.postMessage = function(packet,...args) {
        if (typeof packet === "string" && window.swapPin) {
          const envelope = JSON.parse(packet);
          const request = JSON.parse(envelope.request);
          if (request.operation === "contrast") {
            if (window.resultOnly) {
              // Only the instrumented Worker sees this test control. The
              // actual engine request keeps the production envelope.
              send.call(this,{testSubstitutePin:window.swapPin});
            } else {
              request.instance = window.swapPin;
              packet = JSON.stringify({...envelope,request:JSON.stringify(request)});
            }
          }
        }
        return send.call(this,packet,...args);
      };
    });
    await ready(page);
    const policy = `model Delivery {
      const enabled: Bool
      var done: Bool
      init { not done }
      action deliver() when enabled and not done { done := true }
      temporal Progress = always(not done implies eventually(done))
      scenario Free {}
      scenario Weak extends Free { assume weak_fair(deliver()) }
      scenario On extends Free { bind enabled = true }
      scenario Off extends Free { bind enabled = false }
      check Progress in Free
      check Progress in Weak
      check Progress in On
      check Progress in Off
    }`;
    await openSource(page,policy);
    await page.locator("#scenario").selectOption("Off");
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    const downloaded = page.waitForEvent("download");
    await page.locator("#save-configuration").click();
    const off = await (await downloaded).path();
    await page.locator("#scenario").selectOption("On");
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await expect(page.locator("#stale-result")).toHaveCount(0);
    await page.locator("#use-configuration").click();
    await compare(page,{scenario:"Free",property:"Progress",mode:"fairness",alternative:"Weak"});
    await expect(page.locator("#contrast-alternative-verdict")).toContainText("Weak · holds");
    const {readFile} = await import("node:fs/promises");
    const pin = await readFile(off,"utf8");
    for (const resultOnly of [false, true]) {
      if (resultOnly) {
        await page.evaluate(() => {window.swapPin = null;});
        await page.locator("#run-contrast").click();
        await expect(page.locator("#contrast-alternative-verdict")).toContainText("Weak · holds");
      }
      await page.evaluate(values => Object.assign(window, values), {swapPin:pin, resultOnly});
      await page.locator("#run-contrast").click();
      await expect(page.locator("#transport-status")).toContainText("comparison did not match",{timeout:3000});
      await expect(page.locator("#contrast-alternative-verdict, #contrast-result")).toHaveCount(0);
    }
  });

  async function compare(page, { scenario, property, mode, alternative }) {
    await page.locator("#scenario").selectOption(scenario);
    await page.locator("#property").selectOption(property);
    await page.getByText("Compare two scenarios", { exact: true }).click();
    await page.locator("#contrast-mode").selectOption(mode);
    await page.locator("#contrast-alternative").selectOption(alternative);
    await expect(page.locator("#run-contrast")).toBeEnabled();
    await page.locator("#run-contrast").click();
    await expect(page.locator("#contrast-result")).toBeVisible();
    await expect(page.locator("#contrast-baseline-verdict")).toContainText("violation found");
    await expect(page.locator("#contrast-alternative-verdict")).toContainText("holds");
  }

  test("Fair Lock separates fairness exclusion from the alternative verdict", async ({ page }) => {
    await ready(page);
    await example(page, "fair-lock");
    await compare(page, {
      scenario: "Weak", property: "NoStarvation", mode: "fairness", alternative: "Strong",
    });
    await expect(page.locator("#contrast-disposition")).toContainText("fairness assumptions exclude");
    await expect(page.locator("#contrast-fairness")).toContainText("strong_fair(acquire(");
    await page.getByRole("button", { name: "Loop start" }).click();
    await expect(page.locator("#contrast-state-alternative")).toContainText("same values");
    await expect(page.locator("#contrast-loop-position")).toContainText("Loop position");
    await page.locator("#contrast-replay-baseline").click();
    await expect(page.locator("#contrast-replay-result")).toHaveText("Weak · original trace replayed");
    await expect(page.locator("#contrast-alternative-verdict")).toContainText("Strong · holds");
    await openSource(page, source("fair-lock") + "\n");
    await expect(page.locator("#stale-result")).toBeVisible();
    await expect(page.locator("#contrast-replay-baseline")).toHaveCount(0);
  });

  test("cancel a contrast detail request and retry without losing the summary", async ({ page }) => {
    await page.addInitScript(() => {
      const send = Worker.prototype.postMessage;
      let held = false;
      Worker.prototype.postMessage = function (packet, ...rest) {
        if (!held && typeof packet === "string") {
          const envelope = JSON.parse(packet);
          const request = typeof envelope.request === "string" ? JSON.parse(envelope.request) : {};
          if (request.operation === "contrast" && Object.hasOwn(request, "state")) {
            held = true;
            return;
          }
        }
        return send.call(this, packet, ...rest);
      };
    });
    await ready(page);
    await example(page, "fair-lock");
    await compare(page, {
      scenario: "Weak", property: "NoStarvation", mode: "fairness", alternative: "Strong",
    });
    await page.locator("#contrast-inspect-state").click();
    await expect(page.locator("#cancel")).toBeEnabled();
    await page.locator("#cancel").click();
    await expect(page.locator("#transport-status")).toContainText("Cancelled");
    await expect(page.locator("#contrast-alternative-verdict")).toContainText("Strong · holds");
    await expect(page.locator("#stale-result")).toHaveCount(0);
    await expect(page.locator("#contrast-state-detail")).toHaveCount(0);
    await page.locator("#contrast-inspect-state").click();
    await expect(page.locator("#contrast-state-detail")).toContainText("State 0");
    await expect(page.locator("#contrast-alternative-verdict")).toContainText("Strong · holds");
  });

  test("blocked guard stays available while comparison state details load", async ({page}) => {
    await page.addInitScript(() => {
      const send = Worker.prototype.postMessage;
      Worker.prototype.postMessage = function (packet, ...rest) {
        if (typeof packet === "string") {
          const request = JSON.parse(JSON.parse(packet).request);
          if (request.operation === "contrast" && request.state === 2) {
            window.releaseDetail = () => send.call(this, packet, ...rest);
            return;
          }
        }
        return send.call(this, packet, ...rest);
      };
    });
    await ready(page);
    await example(page, "rollback");
    await compare(page, {scenario:"reorderable",property:"ConvergedWhenQuiescent",mode:"behavior",alternative:"fifo"});
    const guard = page.getByRole("button",{name:"Show guard for deliver"});
    await expect(guard).toBeVisible();
    await page.getByRole("button",{name:"Before blocked call"}).click();
    await expect.poll(() => page.evaluate(()=>typeof window.releaseDetail)).toBe("function");
    await expect(guard).toBeVisible({timeout:1500});
    await guard.click();
    await expect.poll(()=>page.evaluate(()=>window.getSelection().toString()))
      .toBe("queueCanTake(pending, id, order == Fifo)");
    await expect(page.locator("#source-actions")).toContainText("Back to blocked call 3");
    await page.keyboard.press("Alt+Enter");
    await expect(page.locator("#contrast-blocked")).toBeFocused();
    await page.evaluate(()=>window.releaseDetail());
    await expect(page.locator("#contrast-state-detail")).toContainText("State 2");
    await expect(guard).toBeVisible();
    await page.locator("#scenario").selectOption("fifo");
    await expect(guard).toHaveCount(0);
  });

  test("a zero-work comparison reports a cutoff in the transport and evidence panels", async ({ page }) => {
    await ready(page);
    await example(page, "fair-lock");
    await page.locator("#scenario").selectOption("Weak");
    await page.locator("#property").selectOption("NoStarvation");
    await page.getByText("Advanced search options", { exact: true }).click();
    await page.locator("#work-limit").fill("0");
    await page.getByText("Compare two scenarios", { exact: true }).click();
    await page.locator("#contrast-mode").selectOption("fairness");
    await page.locator("#contrast-alternative").selectOption("Strong");
    await page.locator("#run-contrast").click();
    await expect(page.locator("#transport-status")).toContainText("comparison is incomplete");
    await expect(page.locator("#contrast-result")).toContainText("Cutoff");
    await expect(page.locator("#view-comparison")).toHaveText("View incomplete comparison",{timeout:4000});
    await expect(page.locator("#contrast-baseline-verdict")).toContainText("check incomplete");
    await expect(page.locator("#contrast-alternative-verdict")).toContainText("check incomplete");
    await page.locator("#work-limit").fill("1");
    await expect(page.locator("#view-comparison")).toHaveCount(0);
  });

  for (const spec of [
    {
      id: "print-shop", scenario: "ReadThrough", property: "AllOrdersPrinted",
      alternative: "RoutineInspection",
    },
    {
      id: "rollback", scenario: "reorderable", property: "ConvergedWhenQuiescent",
      alternative: "fifo",
    },
    {
      id: "museum-directory", scenario: "AdvertiseCurrentHead", property: "ContentMatchesPosition",
      alternative: "AdvertiseSnapshotPosition",
    },
  ]) {
    test(`behavior comparison verifies both verdicts on ${spec.id}`, async ({ page }) => {
      await ready(page);
      await example(page, spec.id);
      await compare(page, { ...spec, mode: "behavior" });
      await expect(page.locator("#contrast-alternative-verdict")).toContainText(spec.alternative);
      if (spec.id === "print-shop") {
        await expect(page.locator("#contrast-disposition")).toContainText("fairness assumptions exclude");
        await expect(page.locator("#contrast-fairness")).toContainText("weak_fair(inspect())");
      } else if (spec.id === "rollback") {
        await expect(page.locator("#contrast-blocked")).toContainText("Call 3 · deliver(RollbackCommand) is disabled after state 2.");
        await page.getByRole("button", { name: "Before blocked call" }).click();
        await expect(page.locator("#contrast-state-detail")).toContainText("State 2");
        await expect(page.locator("#contrast-position")).toHaveText("State 2 of 4");
        await expect(page.locator("#contrast-inspect-state")).toHaveCount(0);
        await page.getByRole("button",{name:"Show guard for deliver"}).click();
        await expect.poll(()=>page.evaluate(()=>window.getSelection().toString()))
          .toBe("queueCanTake(pending, id, order == Fifo)");
        await expect(page.locator("#source-actions")).toContainText("Back to blocked call 3");
        await page.keyboard.press("Alt+Enter");
        await expect(page.locator("#contrast-blocked")).toBeFocused();
        await expect(page.locator("#contrast-position")).toHaveText("State 2 of 4");
        await page.locator("#contrast-next-state").click();
        await expect(page.locator("#contrast-incoming-call")).toContainText("RollbackCommand");
        await expect(page.locator("#contrast-state-alternative")).toContainText("did not reach");
        await page.locator("#contrast-next-state").click();
        await expect(page.locator("#contrast-position")).toHaveText("State 4 of 4");
        await page.getByRole("button",{name:"Inspect baseline guard for deliver"}).click({timeout:3500});
        await expect.poll(()=>page.evaluate(()=>window.getSelection().toString()))
          .toBe("queueCanTake(pending, id, order == Fifo)");
        await page.keyboard.press("Alt+Enter");
        await expect(page.locator("#contrast-state-detail")).toBeFocused();
        await expect(page.locator("#contrast-position")).toHaveText("State 4 of 4");
        await page.getByRole("button",{name:"Inspect assignment to running"}).click({timeout:3500});
        await page.keyboard.press("Alt+Enter");
        await expect(page.locator("#contrast-state-detail")).toBeFocused({timeout:3000});
        await page.locator("#blocked-link button").click();
        await page.keyboard.press("Alt+Enter");
        await expect(page.locator("#contrast-blocked")).toBeFocused();
        await expect(page.locator("#contrast-position")).toHaveText("State 4 of 4");
        await page.locator("#blocked-link button").click();
        await page.keyboard.insertText("true");
        await expect(page.locator("#stale-result")).toBeVisible();
        await expect(page.locator("#blocked-link, #source-actions button")).toHaveCount(0);
      } else {
        await page.getByRole("button", { name: "First difference" }).click();
        await expect(page.locator("#contrast-state-detail")).toContainText("State 3");
        await expect(page.locator("#contrast-state-detail")).toContainText("displayPosition");
      }
    });
  }

  test("long blocked calls remain readable on phones", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await ready(page);
    const command = "Rollback" + "X".repeat(70);
    await openSource(page, source("rollback").replaceAll("RollbackCommand", command));
    await compare(page, {
      scenario: "reorderable", property: "ConvergedWhenQuiescent",
      alternative: "fifo", mode: "behavior",
    });
    await page.getByRole("button", { name: "Before blocked call" }).click();
    await page.locator("#contrast-next-state").click();
    for (const id of ["contrast-blocked", "contrast-incoming-call"]) {
      const label = page.locator("#" + id);
      await expect(label).toContainText(command);
      expect.soft(await label.evaluate(el => el.scrollWidth <= el.clientWidth), id).toBe(true);
    }
  });

  test("excluding the baseline loop does not hide a different alternative failure", async ({ page }) => {
    await ready(page);
    await openSource(page, readFileSync(deliveryModel, "utf8"));
    await compare(page, {
      scenario: "Fifo", property: "Delivered", mode: "behavior", alternative: "Bypass",
    });
    await expect(page.locator("#contrast-disposition")).toContainText("fairness assumptions exclude");
    await expect(page.locator("#contrast-alternative-verdict")).toContainText("Bypass · holds");
    await expect(page.locator("#contrast-replay-alternative")).toHaveCount(0);

    await page.locator("#contrast-alternative").selectOption("BypassAndLoss");
    await page.locator("#run-contrast").click();
    await expect(page.locator("#contrast-disposition")).toContainText("fairness assumptions exclude");
    await expect(page.locator("#contrast-alternative-verdict")).toHaveText("BypassAndLoss · violation found");
    await page.locator("#contrast-replay-baseline").click();
    await expect(page.locator("#contrast-replay-result")).toHaveText("Fifo · original trace replayed");
    await page.locator("#contrast-replay-alternative").click();
    await expect(page.locator("#contrast-replay-result")).toHaveText("BypassAndLoss · original trace replayed");
    await expect(page.locator("#contrast-alternative-verdict")).toHaveText("BypassAndLoss · violation found");
  });

  test("session reads separate a stale reply, unrelated access and progress", async ({ page }) => {
    await ready(page, "/?example=session-reads");
    await expect(page.locator("#example")).toHaveValue("session-reads");
    await expect(page.locator("#scenario")).toHaveValue("Immediate");
    await expect(page.locator("#property")).toHaveValue("ReadsOwnWrite");
    await page.getByRole("button",{name:"Run check",exact:true}).click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await compare(page, {
      scenario: "Immediate", property: "ReadsOwnWrite", mode: "behavior", alternative: "SessionOnly",
    });
    await expect(page.locator("#contrast-blocked")).toContainText("Call 4 · answerAuthor()");
    await expect(page.locator("#contrast-alternative-verdict")).toContainText("SessionOnly · holds");
    await page.locator("#contrast-replay-baseline").click();
    await expect(page.locator("#contrast-replay-result")).toHaveText("Immediate · original trace replayed");
    for (const [scenario, property, outcome] of [
      ["SessionOnly", "VisitorReadsOld", "found"],
      ["Global", "VisitorReadsOld", "unreachable"],
      ["CopyPossible", "AuthorGetsReply", "violation"],
      ["CopyScheduled", "AuthorGetsReply", "holds"],
    ]) {
      await page.locator("#scenario").selectOption(scenario);
      await page.locator("#property").selectOption(property);
      await page.locator("#run").click();
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", outcome);
    }
  });

  registerEditorCases({test, expect, ready, openSource, source});

  test("variable comparison keeps earlier differences when a blocked path reconverges", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page);
    const model = readFileSync(new URL("../crates/workbench/tests/fixtures/behavior-contrast-prefix.model",import.meta.url),"utf8");
    await openSource(page,model);
    await page.locator("#scenario").selectOption("A");
    await page.locator("#property").selectOption("Safe");
    await page.locator("#compare-heading").click();
    await page.locator("#contrast-alternative").selectOption("B");
    const variables = page.locator("#compare-variables");
    const bad = variables.getByRole("button",{name:"bad",exact:true});
    await bad.focus();
    await page.keyboard.press("Space");
    await expect(bad).toBeFocused();
    await expect(bad).toHaveAttribute("aria-pressed","true");
    await variables.getByRole("button",{name:"phase",exact:true}).click();
    await page.locator("#run-contrast").click();
    const result = page.locator("#compared-variables");
    await expect(result).toContainText("Compared 3 of 4 scheduled states");
    await expect(result).toContainText("No later values were compared.");
    await expect(result.locator("li").first()).toContainText("bad Different at 1 of 3 compared states. Equal again at state 2.");
    await expect(result.locator("li").last()).toContainText("phase Equal at every compared state.");
    await expect(result).toContainText("State 1 · Baseline false · Alternative true");
    await result.getByRole("button",{name:"First differs at state 1"}).focus();
    await page.keyboard.press("Enter");
    await expect(page.locator("#contrast-state-detail")).toBeFocused();
    await expect(page.locator("#contrast-state-detail")).toContainText("State 1");
    await expect(page.locator("#contrast-state-detail")).toContainText("bad");
    await expect(page.locator("#contrast-alternative-verdict")).toContainText("violation found");
    expect(await result.evaluate(el=>el.scrollWidth<=el.clientWidth)).toBe(true);
    await result.getByRole("button",{name:"Show declaration of bad"}).click();
    await page.getByRole("button",{name:"Back to comparison"}).click();
    await expect(result).toBeFocused();
    await expect(page.locator("#contrast-state-detail")).toContainText("State 1");
    await bad.click();
    await expect(page.locator("#stale-result")).toBeVisible();
    await page.locator("#contrast-mode").selectOption("fairness");
    await expect(variables).toHaveCount(0);
    await page.locator("#contrast-mode").selectOption("behavior");
    await expect(variables.locator('[aria-pressed=true]')).toHaveCount(0);
    await bad.click();
    const long = "variable".repeat(12);
    await openSource(page,model.replaceAll("phase",long));
    const wide = variables.getByRole("button",{name:long});
    await expect(wide).toBeVisible();
    expect(await wide.evaluate(el=>el.scrollWidth<=el.clientWidth && el.getBoundingClientRect().right<=innerWidth)).toBe(true);
    await expect(bad).toHaveAttribute("aria-pressed","false");
  });

  test("comparison rejects worker rows labeled with the wrong variable", async ({page}) => {
    await page.context().route("**/pkg/engine-worker.js", async route => {
      const response = await route.fetch();
      const original = await response.text();
      const sender = /(?:const|var) send = \(message\) => self\.postMessage\(JSON\.stringify\(message\)\);/;
      expect(original).toMatch(sender);
      await route.fulfill({response, body: original.replace(sender, `
        const send = message => {
          if (message.type === "result") {
            const envelope = JSON.parse(message.response);
            envelope.report?.assessment?.observations?.variables.reverse();
            message.response = JSON.stringify(envelope);
          }
          self.postMessage(JSON.stringify(message));
        };
      `)});
    });
    await ready(page,"/?example=rollback");
    await page.locator("#scenario").selectOption("reorderable");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    await page.locator("#compare-heading").click();
    await page.locator("#contrast-alternative").selectOption("fifo");
    for (const name of ["pending","running"]) {
      await page.locator("#compare-variables").getByRole("button",{name,exact:true}).click();
    }
    await page.locator("#run-contrast").click();
    await expect(page.locator("#transport-status")).toContainText("did not match the selected variables");
    await expect(page.locator("#compared-variables")).toHaveCount(0);
  });

  test("a blocked projected call does not invent an alternative destination", async ({ page }) => {
    await ready(page);
    await openSource(page, `
model Gate {
  const block: Bool
  var failed: Bool
  init { not failed }
  action change() when not block and not failed { failed := true }
  invariant Safe = not failed
  scenario Open { bind block = false }
  scenario Closed { bind block = true }
  check Safe in Open
  check Safe in Closed
}`);
    await compare(page, { scenario: "Open", property: "Safe", mode: "behavior", alternative: "Closed" });
    await expect(page.locator("#contrast-blocked")).toContainText("Call 1 · change()");
    await page.locator("#contrast-next-state").click();
    await expect(page.locator("#contrast-state-alternative")).toHaveText("The alternative did not reach this state.");
    await expect(page.locator("#contrast-state-detail")).toContainText("Baseline values");
    await expect(page.locator("#contrast-incoming-call")).toHaveText("change()");
    await expect(page.locator("#contrast-alternative-verdict")).toContainText("Closed · holds");
  });
}

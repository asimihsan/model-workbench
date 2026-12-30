// The UI sends comparison, detail, and replay through the real Worker.
import { readFileSync } from "node:fs";

const deliveryModel = new URL("../examples/delivery-policy/delivery.model", import.meta.url);
const sessionReadsModel = new URL("../examples/session-reads/session_reads.model", import.meta.url);

export function registerContrastCases({ test, expect, ready, example, openSource, source }) {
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
    await expect(page.locator("#contrast-baseline-verdict")).toContainText("check incomplete");
    await expect(page.locator("#contrast-alternative-verdict")).toContainText("check incomplete");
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
        await expect(page.locator("#contrast-blocked")).toContainText("Call 3 (deliver)");
        await page.getByRole("button", { name: "Before blocked call" }).click();
        await expect(page.locator("#contrast-state-detail")).toContainText("State 2");
        await page.locator("#contrast-next-state").click();
        await expect(page.locator("#contrast-incoming-call")).toContainText("RollbackCommand");
        await expect(page.locator("#contrast-state-alternative")).toContainText("did not reach");
      } else {
        await page.getByRole("button", { name: "First difference" }).click();
        await expect(page.locator("#contrast-state-detail")).toContainText("State 3");
        await expect(page.locator("#contrast-state-detail")).toContainText("displayPosition");
      }
    });
  }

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
    await ready(page);
    await openSource(page, readFileSync(sessionReadsModel, "utf8"));
    await compare(page, {
      scenario: "Immediate", property: "ReadsOwnWrite", mode: "behavior", alternative: "SessionOnly",
    });
    await expect(page.locator("#contrast-blocked")).toContainText("Call 4 (answerAuthor)");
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

  test("binding preview exposes the policy behind a Fencing result", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/?example=fencing");
    await page.locator("#scenario").selectOption("VolatileFence");
    await page.locator("#property").selectOption("NoStaleWrites");
    const settings=page.locator("#scenario-settings");
    const check = async outcome=>{
      await page.locator("#run").click();
      await expect(page.locator("#stale-result")).toHaveCount(0);
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome",outcome);
      await expect(page.locator("#scenario")).toHaveValue("VolatileFence");
    };
    await check("violation");
    await settings.getByRole("button",{name:"policy = VolatileFence"}).click();
    await expect(page.locator(".cm-content")).toBeFocused();
    await page.locator("#binding-choice").selectOption("Fenced");
    await page.getByRole("button",{name:"Replace VolatileFence with Fenced"}).click();
    await expect(settings).toContainText("policy = Fenced");
    await check("holds");
    await page.locator(".cm-content").focus();
    await page.keyboard.press("Control+z");
    await expect(settings).toContainText("policy = VolatileFence");
    await check("violation");
    expect(await settings.evaluate(el=>el.scrollWidth<=el.clientWidth)).toBe(true);
  });

  test("binding preview never substitutes an invisible choice after cursor movement", async ({page}) => {
    await ready(page);
    const text = "model Choice { enum Policy { A, B, C } const mode: Policy\nscenario Base { bind mode = A }\npredicate Ready = mode == A\nfind instance Ready in Base\n}";
    await openSource(page,text);
    await expect(page.locator("#scenario")).toHaveValue("Base");
    const editor=page.locator(".cm-content");
    await page.locator(".cm-line").filter({hasText:"bind mode"}).click({position:{x:175,y:8}});
    const choice=page.locator("#binding-choice");
    const apply=page.locator("#apply-binding");
    await choice.selectOption("C");
    await expect(apply).toHaveText("Replace A with C");
    await editor.focus();
    await page.keyboard.press("ArrowRight");
    const displayed=await choice.inputValue();
    expect(["B","C"]).toContain(displayed);
    expect(await apply.innerText()).toBe("Replace A with "+displayed);
    await apply.click();
    await expect(editor).toContainText("bind mode = "+displayed);
  });

  test("binding preview changes only the chosen assumption and undo restores the failure", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page);
    const original = ("// 🚎 é\n"+source("rollback")).replaceAll("\n","\r\n");
    const replacement = original.replace("bind order = Reorderable","bind order = Fifo");
    await openSource(page,original);
    await page.locator("#scenario").selectOption("reorderable");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    const check = async outcome => {
      await page.locator("#run").click();
      await expect(page.locator("#stale-result")).toHaveCount(0);
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome",outcome);
    };
    const saved = async () => {
      const file = page.waitForEvent("download");
      await page.getByRole("button",{name:"Save source",exact:true}).click();
      return readFileSync(await (await file).path(),"utf8");
    };
    await check("violation");
    const editor = page.locator(".cm-content");
    await editor.focus();
    await page.keyboard.press("ControlOrMeta+Alt+g");
    const line = original.split("\n").findIndex(text=>text.includes("bind order = Reorderable"))+1;
    await page.locator(".cm-goto-line input").fill(`${line}:10`);
    await page.keyboard.press("Enter");
    await expect(page.locator("#binding-preview")).toContainText("reorderable · order = Reorderable");
    await page.keyboard.press("Alt+Enter");
    await expect(page.locator("#binding-choice")).toBeFocused();
    await expect(page.locator("#apply-binding")).toHaveText("Replace Reorderable with Fifo");
    await expect(page.locator("#stale-result")).toHaveCount(0);
    await page.locator("#apply-binding").click();
    await expect(page.locator("#stale-result")).toBeVisible();
    expect(await saved()).toBe(replacement);
    await check("holds");
    await editor.focus();
    await page.keyboard.press("Control+z");
    await expect(page.locator("#stale-result")).toBeVisible();
    expect(await saved()).toBe(original);
    await check("violation");
    await editor.focus();
    await page.keyboard.press("Control+Shift+z");
    expect(await saved()).toBe(replacement);
    await expect(page.locator("#stale-result")).toBeVisible();
  });

  test("binding preview names inherited effects and isolates adjacent typing", async ({page}) => {
    await ready(page);
    const text = "model Toggle { const enabled: Bool\nscenario Base { bind enabled = true }\nscenario Child extends Base {}\npredicate Ready = enabled\nfind instance Ready in Child\n}";
    await openSource(page,text);
    await expect(page.locator("#scenario")).toHaveValue("Child");
    const editor=page.locator(".cm-content");
    await page.locator("#scenario-settings").getByRole("button",{name:"enabled = true (from Base)"}).click();
    const preview = page.locator("#binding-preview");
    await expect(preview).toContainText("Also changes Child.");
    await expect(preview).toContainText("This edits Base.");
    await page.locator("#apply-binding").click();
    await expect(editor).toContainText("bind enabled = false");
    await page.keyboard.press("ArrowRight");
    await page.keyboard.type(" ");
    await page.keyboard.press("Control+z");
    await expect(editor).toContainText("bind enabled = false");
    await page.keyboard.press("Control+z");
    await expect(editor).toContainText("bind enabled = true");
    await openSource(page,text.replace("\n","\r\n"));
    await page.locator(".cm-line").filter({hasText:"bind enabled"}).click({position:{x:175,y:8}});
    await expect(page.locator("#source-actions")).toContainText("uniform CRLF");
    await expect(page.locator("#apply-binding")).toHaveCount(0);
  });

  test("source actions run the exact Rollback query without searching on cursor movement", async ({page}) => {
    await page.addInitScript(() => {
      window.sent = [];
      const post = Worker.prototype.postMessage;
      Worker.prototype.postMessage = function (...args) {
        window.sent.push(JSON.stringify(args[0]));
        return post.apply(this,args);
      };
    });
    await ready(page);
    await openSource(page,("// 📬 é\n"+source("rollback")).replaceAll("\n","\r\n"));
    await expect(page.locator("#scenario")).toHaveValue("fifo");
    const before = await page.evaluate(()=>window.sent.length);
    const editor = page.locator(".cm-content");
    const action = page.locator("#source-actions button");
    await editor.focus();
    await page.keyboard.press("Control+End");
    await page.keyboard.press("ArrowUp");
    await page.keyboard.press("ArrowUp");
    await page.keyboard.press("Home");
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("ArrowRight");
    await expect(action).toHaveText("Run ConvergedWhenQuiescent in reorderable");
    await page.keyboard.press("ArrowUp");
    await expect(action).toHaveText("Run ConvergedWhenQuiescent in fifo");
    await page.keyboard.press("ArrowUp");
    await expect(action).toHaveCount(0);
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Shift+ArrowDown");
    await expect(action).toHaveCount(0);
    await page.keyboard.press("ArrowRight");
    await expect(action).toHaveText("Run ConvergedWhenQuiescent in reorderable");
    expect(await page.evaluate(()=>window.sent.length)).toBe(before);
    await page.keyboard.press("Tab");
    await expect(action).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page.locator("#scenario")).toHaveValue("reorderable");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await editor.focus();
    await page.keyboard.press("Home");
    await page.keyboard.press("End");
    await page.keyboard.press("Control+ArrowLeft");
    await page.keyboard.type(" ");
    await expect(action).toHaveCount(0);
    await expect(action).toHaveText("Run ConvergedWhenQuiescent in reorderable");
    await expect(page.locator("#stale-result")).toBeVisible();
    await page.keyboard.press("Alt+Enter");
    await expect(page.locator("#stale-result")).toHaveCount(0);
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await editor.focus();
    await page.keyboard.type("!");
    await expect(action).toHaveCount(0);
    await expect(page.locator("#stale-result")).toBeVisible();
  });

  test("source actions connect a variable to Compare and invariant to coverage", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/?example=rollback");
    await page.locator("#scenario").selectOption("reorderable");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    const actions = page.locator("#source-actions");
    await page.locator(".cm-line").filter({hasText:"var running:"}).click({position:{x:36,y:8}});
    await actions.getByRole("button",{name:"Add running to Compare"}).click();
    await expect(page.locator("#contrast-alternative")).toBeFocused();
    await page.locator("#contrast-alternative").selectOption("fifo");
    await page.locator("#run-contrast").click();
    const result = page.locator("#compared-variables");
    await expect(result).toContainText("running Equal at every compared state.");
    await result.getByRole("button",{name:"Show declaration of running"}).click();
    await expect(page.locator(".cm-content")).toBeFocused();
    await expect(actions.getByRole("button",{name:"Back to comparison"})).toBeVisible();
    await page.keyboard.press("Alt+Enter");
    await expect(result).toBeFocused();
    // CodeMirror only renders a window of the document on narrow screens.
    const line = source("rollback").split("\n").findIndex(text=>text.includes("invariant ConvergedWhenQuiescent"))+1;
    await page.locator(".cm-content").focus();
    await page.keyboard.press("ControlOrMeta+Alt+g");
    await page.locator(".cm-goto-line input").fill(`${line}:4`);
    await page.keyboard.press("Enter");
    await page.locator(".cm-line").filter({hasText:"invariant ConvergedWhenQuiescent"}).click({position:{x:36,y:8}});
    await actions.getByRole("button",{name:"Check coverage of ConvergedWhenQuiescent in reorderable"}).click();
    await expect(page.locator("#branch-coverage-heading")).toBeFocused();
    await expect(page.locator("#live-coverage")).toBeVisible();
    await expect(page.locator("#transport-status")).toContainText("Coverage stopped at a violation.");
    await expect(page.locator("#run-coverage")).toBeEnabled();
    expect(await actions.evaluate(el=>el.scrollWidth<=el.clientWidth)).toBe(true);
  });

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
      const sender = "const send = (message) => self.postMessage(JSON.stringify(message));";
      expect(original).toContain(sender);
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
    await expect(page.locator("#contrast-blocked")).toContainText("Call 1 (change)");
    await page.locator("#contrast-next-state").click();
    await expect(page.locator("#contrast-state-alternative")).toHaveText("The alternative did not reach this state.");
    await expect(page.locator("#contrast-state-detail")).toContainText("Baseline values");
    await expect(page.locator("#contrast-incoming-call")).toHaveText("change()");
    await expect(page.locator("#contrast-alternative-verdict")).toContainText("Closed · holds");
  });
}

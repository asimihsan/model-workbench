import { registerPolicyCases } from "./browser-policy-cases.mjs";
import { registerChoiceCases } from "./browser-choice-cases.mjs";
import { registerWitnessCases } from "./browser-witness-cases.mjs";
import { readFileSync } from "node:fs";

export function registerResultCases({test, expect, ready, example, run}) {
  registerWitnessCases({test, expect, ready, run});

  registerChoiceCases({test, expect, run});

  test("tab labels distinguish bundled designs without exporting draft names", async ({page})=>{
    await ready(page,"/?example=backup-upload");
    await expect(page).toHaveTitle("Backup · original — Model Workbench",{timeout:3000});
    await page.locator("#example").selectOption("backup-reconnect");
    await expect(page).toHaveTitle("Backup · reconnect — Model Workbench");
    const editor = page.locator(".cm-content");
    await editor.click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.insertText("model PrivateDraft { init { true } invariant Internal = true scenario Local {} check Internal in Local }");
    await expect(page).toHaveTitle("Your model — Model Workbench");
    await expect(page.locator("#property")).toHaveValue("Internal");
    await expect(page).toHaveTitle("Your model — Model Workbench");
  });

  test("long unresolved names stay readable on phones", async ({page})=>{
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/?example=backup-upload");
    const name = "BackupFinishes".repeat(12);
    const model = readFileSync(new URL("../site/docs/backup-upload.model",import.meta.url),"utf8");
    await page.locator("#source-file").setInputFiles({
      name:"long.model", mimeType:"text/plain", buffer:Buffer.from(model.replaceAll("BackupFinishes",name)),
    });
    await expect(page.locator("#property")).toHaveValue(name);
    await page.locator(".advanced summary").click();
    await page.locator("#work-limit").fill("1");
    await run(page,"cutoff");
    const message = page.locator("#evidence-interpretation");
    await expect(message).toContainText(name + " remains unresolved");
    expect(await message.evaluate(el=>el.scrollWidth<=el.clientWidth)).toBe(true);
  });

  test("an unfinished search names the unresolved question and separates the method", async ({page})=>{
    await ready(page,"/?example=backup-upload");
    await page.locator(".advanced summary").click();
    await page.locator("#work-limit").fill("1");
    await run(page,"cutoff");
    await expect(page.locator("#evidence-interpretation")).toContainText("BackupFinishes remains unresolved",{timeout:3000});
    await expect(page.locator("#selected-solver")).toContainText("Method · Exhaustive");
    await page.locator("#work-limit").fill("5000000");
    await expect(page.locator("#evidence-interpretation")).not.toContainText("remains unresolved");
    await run(page,"holds");
    await expect(page.locator("#evidence-interpretation")).not.toContainText("remains unresolved");
  });

  test("wrapped source keeps the entire drop guard readable without changing evidence", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page, "/?example=backup-upload");
    await run(page,"holds");
    const editor = page.locator(".cm-content");
    const source = await editor.textContent();
    const line = editor.locator(".cm-line").filter({hasText:"connectionDrops() when uploaded and not disconnected"});
    await expect(line).toHaveCount(1);
    for (const width of [390, 1280, 360]) {
      await page.setViewportSize({width,height:844});
      await expect.poll(() => line.evaluate(element => {
        const frame = element.closest(".cm-scroller").getBoundingClientRect();
        const range = document.createRange();
        range.selectNodeContents(element);
        const pieces = Array.from(range.getClientRects());
        return pieces.length > 0 && pieces.every(r => r.left >= frame.left - 1 && r.right <= frame.right + 1);
      }), {timeout:3000}).toBe(true);
      expect(await editor.textContent()).toEqual(source);
      await expect(page.locator("#stale-result")).toHaveCount(0);
      await expect(page.locator("#example")).toHaveValue("backup-upload");
    }
  });

  for (const width of [360, 390, 768, 1280]) {
    test(`investigation navigation keeps the current evidence at ${width}px`, async ({page}) => {
      await page.setViewportSize({width, height: 844});
      await ready(page, "/?example=rollback");
      await page.locator("#scenario").selectOption("fifo");
      await page.locator("#property").selectOption("ConvergedWhenQuiescent");
      await run(page, "holds");
      const nav = page.getByRole("navigation", {name:"Investigation"});
      const result = await page.locator("#check-evidence").innerText();
      for (const [name, target] of [
        ["Coverage", "branch-coverage-heading"], ["Source", "source-heading"],
        ["Compare", "compare-heading"], ["Configuration and traces", "artifact-heading"],
        ["Recording", "recording-heading"], ["View result", "check-evidence"], ["Query", "query-bar"],
      ]) {
        const link = nav.getByRole("link", {name, exact:true});
        await link.focus();
        await page.keyboard.press("Enter");
        const destination = page.locator("#" + target);
        await expect(destination).toBeFocused();
        await expect(destination).toBeInViewport();
        // A sticky shortcut bar can hide a focused fragment even inside the viewport.
        if (name !== "Query") {
          await expect(nav).toBeInViewport({ratio:1});
          const top = await destination.evaluate(el => el.getBoundingClientRect().top);
          const bottom = await nav.evaluate(el => el.getBoundingClientRect().bottom);
          expect(top, name).toBeGreaterThanOrEqual(bottom);
        }
        if (name === "Compare") await expect(page.locator("#contrast-mode")).toBeVisible();
        if (name === "Coverage") {
          await page.locator("#run-coverage").click();
          await expect(page.locator("#live-coverage")).toContainText("Condition true · Observed");
        }
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
      }
      await expect(page.locator("#scenario")).toHaveValue("fifo");
      await expect(page.locator("#property")).toHaveValue("ConvergedWhenQuiescent");
      expect(await page.locator("#check-evidence").innerText()).toEqual(result);
      await expect(page.locator("#live-coverage")).toContainText("Condition true · Observed");
    });
  }

  test("dependency reads wrap long state names on mobile", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page, "/?example=rollback");
    const name = "state".repeat(32);
    const source = readFileSync(new URL("../examples/rollback/rollback.model",import.meta.url),"utf8")
      .replaceAll(/\brunning\b/g,name);
    await page.locator("#source-file").setInputFiles({name:"mobile.model",mimeType:"text/plain",buffer:Buffer.from(source)});
    await page.locator("#scenario").selectOption("fifo");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    await page.getByRole("button",{name:"Inspect dependencies"}).click();
    await expect(page.locator("#dependency-report")).toContainText(name);
    expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  });

  test("cancelling dependency inspection preserves replay and coverage", async ({page}) => {
    await page.addInitScript(() => {
      const send = Worker.prototype.postMessage;
      Worker.prototype.postMessage = function(packet,...rest) {
        if (typeof packet === "string" && JSON.parse(packet).request?.includes('"inspect_property"')) {
          Worker.prototype.postMessage = send;
          return;
        }
        return send.call(this,packet,...rest);
      };
    });
    await ready(page, "/?example=rollback");
    await page.locator("#scenario").selectOption("reorderable");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    await run(page,"violation");
    await page.locator("#run-coverage").click();
    await expect(page.locator("#live-coverage")).toContainText("Violation");
    await page.getByRole("button",{name:"Inspect dependencies"}).click();
    await page.locator("#cancel").click();
    await expect(page.locator("#transport-status")).toContainText("Cancelled");
    await expect(page.locator("#live-coverage")).toContainText("Violation",{timeout:2500});
    await expect(page.locator("#stale-result")).toHaveCount(0);
    await expect(page.locator("#replay")).toBeEnabled();
  });

  test("live coverage returns to the second condition until the caret moves", async ({page}) => {
    // Keep the previous example selectable while the replacement source loads.
    await page.addInitScript(()=>{
      const read = File.prototype.arrayBuffer;
      File.prototype.arrayBuffer = async function(){
        if (this.name === "paired.model") await new Promise(done=>setTimeout(done,250));
        return read.call(this);
      };
    });
    await ready(page, "/?example=rollback");
    const original = readFileSync(new URL("../examples/rollback/rollback.model",import.meta.url),"utf8");
    const text = "// 📬 résumé\n" + original.replace("Quiescent implies running == intent",
      "(Quiescent implies running == intent) and (running == intent implies true)");
    await page.locator("#source-file").setInputFiles({
      name:"paired.model", mimeType:"text/plain", buffer:Buffer.from(text.replaceAll("\n","\r\n")),
    });
    await expect(page.locator("#example")).toHaveValue("");
    await expect(page.locator("#run")).toBeEnabled();
    await page.locator("#scenario").selectOption("fifo");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    await page.locator("#run-coverage").click();
    const rows = page.locator("#live-coverage li").filter({hasText:"Show condition in source"});
    await expect(rows).toHaveCount(2);
    const second = rows.nth(1);
    await expect(second).toContainText("running == intent implies true");
    await second.getByRole("button").click();
    await page.keyboard.press("Alt+Enter");
    await expect(second).toBeFocused();
    await second.getByRole("button").click();
    const back = page.getByRole("button",{name:"Back to coverage",exact:true});
    await expect(back).toBeVisible();
    await page.keyboard.press("ArrowLeft");
    await expect(back).toHaveCount(0);
  });

  test("live coverage distinguishes a disabled safeguard from a cutoff without files", async ({page}) => {
    await ready(page, "/?example=rollback");
    await page.locator("#scenario").selectOption("fifo");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    await run(page, "holds");
    await page.getByRole("link",{name:"View result"}).click();
    await page.getByRole("link",{name:"Inspect branch coverage"}).click();
    const runCoverage = page.getByRole("button", {name:"Check coverage",exact:true});
    const report = page.locator("#live-coverage");
    await runCoverage.click();
    await expect(report).toContainText("Condition true · Observed");
    await expect(report).toContainText("deliver · Changed state");
    const inspect = page.getByRole("button",{name:"Inspect dependencies"});
    const dependencies = page.locator("#dependency-report");
    await inspect.click();
    await expect(dependencies).toContainText("pending (current via helper)");
    await expect(dependencies).toContainText("deliver write targets · pending, running");
    await expect(report).toContainText("deliver · Changed state");
    const editor = page.locator(".cm-content");
    const model = readFileSync(new URL("../examples/rollback/rollback.model",import.meta.url),"utf8");
    await editor.click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.insertText(model.replace("when queueCanTake(", "when false and queueCanTake("));
    await expect(report).toHaveCount(0);
    await runCoverage.click();
    await expect(report).toContainText("Holds");
    await expect(report).toContainText("This implication was never exercised");
    await expect(report).toContainText("deliver · Disabled");
    await expect(dependencies).toHaveCount(0);
    await inspect.click();
    await expect(dependencies).toContainText("deliver write targets · pending, running");
    await expect(report).toContainText("deliver · Disabled");
    await report.getByRole("button",{name:"Show condition in source"}).click();
    const back = page.getByRole("button",{name:"Back to coverage", exact:true});
    await expect(back).toBeVisible({timeout:3000});
    await expect(editor).toBeFocused();
    await page.keyboard.press("Alt+Enter");
    await expect(report.locator("li").filter({hasText:"never exercised"})).toBeFocused();
    await expect(dependencies).toContainText("deliver write targets · pending, running");
    await report.getByRole("button",{name:"Show condition in source"}).click();
    await expect(back).toBeVisible();
    await page.locator(".advanced summary").click();
    await page.locator("#work-limit").fill("0");
    await expect(report).toHaveCount(0);
    await runCoverage.click();
    await expect(report).toContainText("Cutoff");
    await expect(report).toContainText("Unknown");
    await expect(back).toHaveCount(0);
    await report.getByRole("button",{name:"Show condition in source"}).click();
    await back.click();
    await expect(report.locator("li").filter({hasText:"Unknown"}).first()).toBeFocused();
    await expect(dependencies).toHaveCount(0);
    await inspect.click();
    await expect(dependencies).toContainText("Upstream dependencies unknown");
    await expect(dependencies).not.toContainText("write targets");
    await expect(report).not.toContainText("Never observed");
    await expect(report).not.toContainText("Disabled");
    await page.locator("#solver").selectOption("owned");
    await runCoverage.click();
    await expect(page.locator("#transport-status")).toContainText("requires exhaustive");
    await expect(report).toHaveCount(0);
  });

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
    await page.locator(".advanced summary").click();
    await page.locator("#solver").selectOption("standard");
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

  test("legacy reports cannot supply a verified expectation label", async ({page}) => {
    await page.context().route("**/pkg/engine-worker.js", async route => {
      const worker = await route.fetch();
      const script = await worker.text();
      const execute = "const response = session.execute(request.request);";
      expect(script).toContain(execute);
      await route.fulfill({response:worker,body:script.replace(execute,`
        let response = session.execute(request.request);
        const raw = JSON.parse(response);
        if (JSON.parse(request.request).operation === "check" && raw.ok) {
          raw.report.verification = {};
          raw.report.expectation_note = "Expected holds · met";
          response = JSON.stringify(raw);
        }
      `)});
    });
    await ready(page);
    await example(page,"rollback");
    await page.locator(".advanced summary").click();
    await page.locator("#solver").selectOption("standard");
    await run(page,"violation");
    await expect(page.locator("#query-expectation")).toHaveCount(0,{timeout:1500});
  });

  test("verified solver shows the selected engine and preserves its evidence", async ({page}) => {
    const owned = (process.env.WORKBENCH_EXPECT_OWNED_SOLVER ?? "1") === "1";
    const model = readFileSync(new URL("../examples/structural-proof/publishing.model", import.meta.url), "utf8");
    await ready(page);
    await page.locator("#source-file").setInputFiles({
      name: "publishing.model", mimeType: "text/plain", buffer: Buffer.from(model.replace("check Valid in S", "check Valid in S expect holds")),
    });
      await expect(page.locator("#property")).toHaveValue("Valid");
      await expect(page.locator("#run")).toBeEnabled();
    await page.locator(".advanced summary").click();

    await expect(page.locator("#solver")).toHaveValue("auto");
    await page.locator("#work-limit").fill("0");
    await run(page, "cutoff");
    await expect(page.locator("#selected-solver")).toContainText(
      owned ? "Owned structural solver" : "Owned solver unavailable in this build",
    );
    await expect(page.locator("#save-configuration")).toBeDisabled();

    if (owned) {
      await page.locator("#work-limit").fill("5000000");
      await run(page, "holds");
      await expect(page.locator("#solver-evidence")).toContainText("Contradiction proof checked");
      await expect(page.locator("#stat-work")).toHaveText(/^\d+$/);
      await expect(page.locator("#stat-states")).toHaveCount(0);
      await expect(page.locator("#query-expectation")).toHaveText("Expected holds · met");
      await page.locator("#use-configuration").click();
      await run(page, "holds");
      await expect(page.locator("#query-expectation")).toHaveCount(0);
      await expect(page.locator("#selected-solver")).toContainText("Pinned configuration");
    } else {
      await page.locator("#solver").selectOption("owned");
      await page.locator("#run").click();
      await expect(page.locator("#engine-error")).toContainText("does not include the owned solver");
      await expect(page.locator("#verdict")).toHaveCount(0);
    }
  });

  registerPolicyCases({test,expect,ready,run});

  test("verified solver explains a structural absence without claiming exhaustive traversal", async ({page}) => {
    test.skip(process.env.WORKBENCH_EXPECT_OWNED_SOLVER === "0", "Requires the structural solver");
    await ready(page, "/?example=flexible-paxos");
    await page.locator("#scenario").selectOption("Safe");
    await page.locator("#property").selectOption("NoDesign");
    await run(page, "instance_not_found");
    await expect(page.locator("#selected-solver")).toContainText("Owned structural solver");
    await expect(page.locator("#evidence-interpretation")).toContainText("No legal configuration");
    await expect(page.locator("#solver-evidence")).toContainText("Contradiction proof checked");
    await expect(page.locator("#stat-states")).toHaveCount(0);
    await page.locator(".advanced summary").click();
    await page.locator("#work-limit").fill("0");
    await run(page, "cutoff");
    await expect(page.locator("#evidence-interpretation")).toContainText("question remains open");
  });

  test("Fair Lock explains intermittent eligibility and links back to the replay", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page);
    await example(page,"fair-lock");
    await run(page,"violation");
    await page.locator("#explain-fairness").click();
    const panel = page.locator("#replay-fairness");
    await expect(panel).toContainText("Showing 4 of 4 grounded rules");
    const waiting = panel.locator("li").filter({hasText:"wait forever"});
    await expect(waiting).toHaveCount(1);
    await expect(waiting).toContainText("Weak · acquire(");
    expect(await panel.evaluate(el=>el.scrollWidth<=el.clientWidth)).toBe(true);
    for (const label of ["Enabled at state","Disabled at state","Satisfied by step"]) {
      const link = (label.startsWith("Satisfied") ? panel : waiting).getByRole("button",{name:new RegExp(label)}).first();
      const index = (await link.innerText()).split(" ").at(-1);
      await link.click();
      await expect(page.locator("#step-index")).toHaveValue(index);
      await expect(page.locator("#selected-step")).toBeFocused();
    }
    await page.locator("#scenario").selectOption("Strong");
    await expect(panel).toHaveCount(0);
  });

  test("verified solver keeps temporal replay available and invalidates it on edit", async ({page}) => {
    await page.context().route("**/pkg/engine-worker.js", async (route) => {
      const worker = await route.fetch();
      const script = await worker.text();
      const execute = "const response = session.execute(request.request);";
      expect(script).toContain(execute);
      await route.fulfill({ response: worker, body: script.replace(execute, `
        let response = session.execute(request.request);
        const input = JSON.parse(request.request);
        const envelope = JSON.parse(response);
        if (input.operation === "replay" && envelope.ok) {
          const report = envelope.report;
          if (input.work_limit === "1000001") {
            report.work = "1000002";
          } else if (input.work_limit === "1000002") {
            report.trace_sha256 = "0".repeat(64);
          } else if (input.work_limit === "1000003") {
            delete report.work;
          } else if (input.work_limit === "1000004") {
            delete report.witness;
          } else if (input.work_limit === "1000005") {
            delete envelope.ok;
          } else if (input.work_limit === "1000006") {
            Object.assign(report.fairness, {grounded_rules:0,rules:[]});
          } else if (input.work_limit === "1000007") {
            delete report.fairness;
          }
          response = JSON.stringify(envelope);
        }
      `) });
    });
    await ready(page);
    await example(page, "fair-lock");
    await page.locator(".advanced summary").click();
    await page.locator("#solver").selectOption("exhaustive");
    await run(page, "violation");
    await expect(page.locator("#save-trace")).toBeEnabled();
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
    await page.locator("#scenario").selectOption("Strong");
    await run(page, "holds");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
    await expect(page.locator("#scenario")).toHaveValue("Strong");
    await expect(page.locator(".query-kind")).toHaveText("NoStarvation in Weak");
    await expect(page.locator("#transport-status")).toHaveText("Replay validated for the recorded selection.");

    const allowance = page.locator("#work-limit");
    await allowance.fill("1000000");
    await expect(page.locator("#stale-result")).toBeVisible();

    for (const limit of ["1000001", "1000002", "1000003", "1000004", "1000005", "1000006", "1000007"]) {
      await allowance.fill(limit);
      await page.locator("#replay").click();
      await expect(page.locator("#engine-error")).toContainText("invalid replay evidence");
      await expect(page.locator("#verdict")).toHaveCount(0);
    }
    await allowance.fill("0");
    await page.locator("#replay").click();
    await expect(page.locator(".error-kind")).toHaveText("cutoff");
    await expect(page.locator("#verdict")).toHaveCount(0);

    await allowance.fill("1000000");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
    await expect(page.locator("#stale-result")).toHaveCount(0);
    const editor = page.locator(".cm-content");
    await editor.click();
    await page.keyboard.press("ControlOrMeta+End");
    await page.keyboard.insertText("\n// Source changed after replay");
    await expect(page.locator("#stale-result")).toBeVisible();
    await expect(page.locator("#evidence-interpretation")).toContainText("earlier inputs");
  });

  test("verified solver cancellation clears pending evidence and replaces the worker", async ({page}) => {
    await page.context().route("**/pkg/engine-worker.js", async (route) => {
      const response = await route.fetch();
      const original = await response.text();
      const execute = "const response = session.execute(request.request);";
      expect(original).toContain(execute);
      await route.fulfill({
        response,
        body: original.replace(execute, `
          if (JSON.parse(request.request).operation === "check_verified") {
            await new Promise(() => {});
          }
          ${execute}
        `),
      });
    });
    await ready(page);
    await example(page, "fair-lock");
    await page.locator(".advanced summary").click();
    await expect(page.locator("#solver")).toHaveValue("auto");
    await page.locator("#run").click();
    await expect(page.locator("#cancel")).toBeEnabled();
    await page.locator("#cancel").click();
    await expect(page.locator("#transport-status")).toContainText("Cancelled");
    await expect(page.locator("#verdict")).toHaveCount(0);
    await expect(page.locator("#save-trace")).toBeDisabled();
    await page.locator("#solver").selectOption("standard");
    await run(page, "violation");
  });

}

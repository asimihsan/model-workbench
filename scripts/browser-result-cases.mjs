import { readFileSync } from "node:fs";

export function registerResultCases({test, expect, ready, example, run}) {
  test("lease guide uses six ordinary checks and retires stale guidance", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/?example=fencing");
    const guide = page.locator("#handoff-guide");
    await page.getByRole("link",{name:"Lease guide"}).press("Enter");
    await expect(guide).toBeFocused();
    const questions = guide.getByRole("group",{name:"Fencing questions"}).getByRole("button");
    await expect(questions).toHaveCount(6);
    const prompt = guide.getByRole("status");
    for (const [index,scenario,property,verdict,prediction,inspection] of [
      [0,"Safe","GrantAloneIsNotFence","found","Bob hold","final state"],
      [1,"Safe","GrantBlocksFirstOldWrite","violation","immediately","last two states"],
      [2,"Safe","NoStaleWrites","holds","older token","event that starts"],
      [3,"Safe","NewOwnerWrote","found","never write","one successful write"],
      [4,"LeaseOnly","NoStaleWrites","violation","without checking","after delivery"],
      [5,"VolatileFence","NoStaleWrites","violation","forgets","Find restart"],
    ]) {
      await questions.nth(index).press("Enter");
      await expect(questions.nth(index)).toHaveAttribute("aria-pressed","true");
      await expect(page.locator("#scenario")).toHaveValue(scenario);
      await expect(page.locator("#property")).toHaveValue(property);
      await expect(prompt).toContainText(prediction);
      await guide.locator("#guide-run").press("Enter");
      await expect(prompt).toContainText(inspection);
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome",verdict);
      expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
    }
    await guide.getByRole("link",{name:"View evidence"}).press("Enter");
    await expect(page.locator("#check-evidence")).toBeFocused();
    await page.locator("#replay-witness").click();
    await expect(page.locator(".replay-diagram")).toContainText("Replay verified");
    await page.locator(".advanced summary").click();
    await page.locator("#work-limit").fill("0");
    await expect(prompt).not.toContainText("Find restart");
    await guide.locator("#guide-run").click();
    await expect(prompt).toContainText("question remains open");
    await page.locator(".cm-content").press("Control+End");
    await page.keyboard.type(" ");
    await expect(guide).toHaveCount(0);
    await expect(page.getByRole("link",{name:"Lease guide"})).toHaveCount(0);
  });

  test("a valid trace from another question cannot supply the replay diagram", async ({page}) => {
    await page.route("**/pkg/engine-worker.js", async route => {
      const worker = await route.fetch();
      const script = await worker.text();
      const execute = "const response = session.execute(request.request);";
      expect(script).toContain(execute);
      await route.fulfill({response:worker,body:script.replace(execute, `
        let response = session.execute(request.request);
        const input = JSON.parse(request.request);
        if (input.operation === "check_verified" && input.property === "ConvergedWhenQuiescent") {
          const other = JSON.parse(session.execute(JSON.stringify({...input,property:"Quiescent"})));
          const envelope = JSON.parse(response);
          if (!other.report.trace || other.report.trace === envelope.report.trace) throw Error("Missing alternative");
          envelope.report.trace = other.report.trace;
          response = JSON.stringify(envelope);
        }
      `)});
    });
    await ready(page, "/?example=rollback");
    await run(page,"violation");
    await page.locator("#replay-witness").click();
    await expect(page.locator(".replay-diagram")).toContainText("No matching trace");
    await page.locator("#draw-replay").click();
    await expect(page.locator(".replay-diagram")).toContainText("No matching trace");
    await expect(page.locator(".replay-diagram iframe")).toHaveCount(0);
  });

  test("replay beside a mobile witness preserves the selected step and verdict", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page, "/?example=rollback");
    await run(page, "violation");
    await page.locator("#step-index").fill("2");
    await page.locator("#step-index").press("Tab");
    const replay = page.getByRole("button",{name:"Replay this execution"});
    await replay.focus();
    await replay.press("Enter");
    await expect(page.locator(".replay-diagram")).toContainText("Replay verified · 4 steps · 682 work units");
    await expect(page.locator("#step-index")).toHaveValue("2");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await expect(page.locator(".replay-diagram iframe")).toHaveCount(0);
    await page.locator("#scenario").selectOption("fifo");
    await expect(replay).toHaveCount(0);
    await expect(page.getByText("Replay verified",{exact:false})).toHaveCount(0);
  });

  test("replay diagram module failure leaves checking available", async ({page}) => {
    await page.route("**/diagram.js", route => route.abort());
    await ready(page, "/?example=rollback");
    await run(page, "violation");
    await page.locator("#draw-replay").click();
    await expect(page.locator(".replay-diagram")).toContainText("could not load");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
  });

  test("replay beside a mobile witness keeps large checked states local", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    const phases = Array.from({length:91},(_,i)=>"P"+i);
    const actions = phases.slice(1).map((phase,i)=>
      `action advance${i}() when phase == P${i} { phase := ${phase} }`).join("\n");
    const flags = "A,B,C,D,E,F,G,H,I,J,K,L";
    const model = `model Pipeline {
      enum Phase { ${phases.join(",")} }
      enum Flag { ${flags} }
      var phase: Phase
      var seen: Set<Flag>
      init { phase == P0 and seen == { ${flags} } }
      ${actions}
      predicate Done = phase == P90
      scenario Run {}
      find reachable Done in Run
    }`;
    await ready(page, "/?example=rollback");
    await page.locator("#source-file").setInputFiles({
      name:"pipeline.model", mimeType:"text/plain", buffer:Buffer.from(model)
    });
    await expect(page.locator("#property")).toHaveValue("Done");
    await page.locator(".advanced summary").click();
    await page.locator("#work-limit").fill("10000000");
    await run(page, "found");
    await page.locator("#replay-witness").click();
    await expect(page.locator(".replay-diagram")).toContainText("Replay verified · 90 steps",{timeout:5000});
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","found");
  });

  for (const cancel of [true, false]) {
    test(`replay beside a mobile witness restores keyboard focus on ${cancel ? "cancel" : "completion"}`, async ({page}) => {
      let release;
      const held = new Promise(resolve => { release = resolve; });
      await page.route("**/tool-worker.js", async route => {
        await held;
        await route.continue();
      }, {times:1});
      await page.setViewportSize({width:390,height:844});
      await ready(page, "/?example=rollback");
      await run(page, "violation");
      const start = page.locator("#replay-witness");
      const requested = page.waitForRequest("**/tool-worker.js");
      await start.press("Enter");
      await requested;
      const stop = page.getByRole("button",{name:"Cancel replay"});
      await stop.focus();
      if (cancel) await stop.press("Enter");
      release();
      await expect(start).toBeFocused({timeout:4000});
      await expect(page.locator(".replay-diagram [role=status]")).toContainText(cancel ? "Replay cancelled" : "Replay verified");
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    });
  }

  test("cancel a replay diagram without disturbing the witness", async ({page}) => {
    let release;
    const held = new Promise(resolve => { release = resolve; });
    await page.route("**/tool-worker.js", async route => {
      await held;
      await route.continue();
    }, {times:1});
    await ready(page, "/?example=rollback");
    await run(page, "violation");
    const requested = page.waitForRequest("**/tool-worker.js");
    await page.locator("#draw-replay").click();
    await requested;
    await page.getByRole("button",{name:"Cancel diagram"}).click();
    release();
    await expect(page.locator(".replay-diagram [role=status]")).toHaveText("Diagram cancelled.");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await page.route("**/mermaid.min.js", route => route.abort());
    await page.locator("#draw-replay").click();
    await expect(page.locator(".replay-diagram")).toContainText("Could not render");
    await expect(page.getByRole("button",{name:"Save Mermaid"})).toBeVisible();
    await expect(page.locator(".replay-diagram iframe")).toHaveCount(0);
  });

  for (const [model, scenario, property, steps] of [
    ["rollback","reorderable","ConvergedWhenQuiescent",4],
    ["fair-lock","Weak","NoStarvation",7],
  ]) {
    test(`draw and save a local replay diagram for ${model}`, async ({page}) => {
      const requests = [];
      page.on("request", req => requests.push(req.url()));
      await page.setViewportSize({width:390,height:844});
      await ready(page, "/nested/workbench/?example="+model);
      await page.locator("#scenario").selectOption(scenario);
      await page.locator("#property").selectOption(property);
      await run(page, "violation");
      if (model === "fair-lock") {
        await page.locator("#replay").click();
        await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
      }
      expect(requests.some(url => url.endsWith("/mermaid.min.js"))).toBe(false);
      await page.getByRole("button",{name:"Draw execution diagram"}).click();
      const panel = page.locator(".replay-diagram");
      await expect(panel).toContainText(`Replayed ${steps} steps`);
      const img = page.frameLocator(".replay-diagram iframe").locator("img");
      await expect(img).toBeVisible();
      expect(await img.evaluate(el=>el.naturalWidth)).toBeGreaterThan(100);
      expect(await img.evaluate(el=>el.getBoundingClientRect().right <= innerWidth)).toBe(true);
      const frame = page.frameLocator(".replay-diagram iframe");
      await frame.getByRole("button", {name:"Actual size"}).press("Enter");
      expect(await img.evaluate(el=>el.clientWidth === el.naturalWidth)).toBe(true);
      const pane = frame.getByRole("region",{name:"Execution diagram"});
      await pane.press("ArrowRight");
      await expect.poll(() => pane.evaluate(el => el.scrollLeft)).toBeGreaterThan(0);
      await frame.getByRole("button", {name:"Fit width"}).press("Enter");
      expect(await img.evaluate(el=>el.getBoundingClientRect().right <= innerWidth)).toBe(true);
      expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
      expect(requests.every(url => !/^https?:/.test(url) || new URL(url).origin === new URL(page.url()).origin)).toBe(true);
      await panel.locator("summary").click();
      const text = await panel.locator("pre").innerText();
      expect(text).toContain("sequenceDiagram");
      expect(text).toContain("replayed "+property);
      expect(text.includes("loop repeats forever")).toBe(model==="fair-lock");
      const saved = page.waitForEvent("download");
      await panel.getByRole("button",{name:"Save Mermaid"}).click();
      const download = await saved;
      expect(download.suggestedFilename()).toBe("execution.mmd");
      expect(readFileSync(await download.path(),"utf8")).toBe(text);
      await page.locator(".cm-content").click();
      await page.keyboard.insertText(" ");
      await expect(page.locator("#stale-result")).toBeVisible();
      await expect(page.locator("#draw-replay,.replay-diagram")).toHaveCount(0);
    });
  }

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

  test("live coverage distinguishes a disabled safeguard from a cutoff without files", async ({page}) => {
    await ready(page, "/?example=rollback");
    await page.locator("#scenario").selectOption("fifo");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    await run(page, "holds");
    await page.getByRole("link",{name:"View result"}).click();
    await page.getByRole("link",{name:"Inspect branch coverage"}).click();
    const runCoverage = page.getByRole("button", {name:"Check coverage"});
    const report = page.locator("#live-coverage");
    await runCoverage.click();
    await expect(report).toContainText("Condition true · Observed");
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
    await report.getByRole("button",{name:"Show condition in source"}).click();
    await expect(editor).toBeFocused();
    await page.locator(".advanced summary").click();
    await page.locator("#work-limit").fill("0");
    await expect(report).toHaveCount(0);
    await runCoverage.click();
    await expect(report).toContainText("Cutoff");
    await expect(report).toContainText("Unknown");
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

  test("verified solver shows the selected engine and preserves its evidence", async ({page}) => {
    const owned = (process.env.WORKBENCH_EXPECT_OWNED_SOLVER ?? "1") === "1";
    const model = readFileSync(new URL("../examples/structural-proof/publishing.model", import.meta.url), "utf8");
    await ready(page);
    await page.locator("#source-file").setInputFiles({
      name: "publishing.model", mimeType: "text/plain", buffer: Buffer.from(model),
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
      await page.locator("#use-configuration").click();
      await run(page, "holds");
      await expect(page.locator("#selected-solver")).toContainText("Pinned configuration");
    } else {
      await page.locator("#solver").selectOption("owned");
      await page.locator("#run").click();
      await expect(page.locator("#engine-error")).toContainText("does not include the owned solver");
      await expect(page.locator("#verdict")).toHaveCount(0);
    }
  });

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

    for (const limit of ["1000001", "1000002", "1000003", "1000004", "1000005"]) {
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

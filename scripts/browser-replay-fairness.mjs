export function registerFairnessCases({test, expect, ready, example, run}) {
  test("ordered fairness discards results and ranks when refreshed choices lose their group", async ({page}) => {
    await page.addInitScript(() => {
      const descriptor = Object.getOwnPropertyDescriptor(Worker.prototype,"onmessage");
      Object.defineProperty(Worker.prototype,"onmessage",{
        ...descriptor,
        set(listener) {
          if (!listener) return descriptor.set.call(this,listener);
          descriptor.set.call(this,function(event) {
            const message=JSON.parse(event.data);
            if (window.dropGroups && message.type==="result" && JSON.parse(message.response).report?.kind==="description") {
              window.dropGroups=false;
              delete message.presentation_sha256;
              return listener.call(this,new MessageEvent("message",{data:JSON.stringify(message)}));
            }
            listener.call(this,event);
          });
        }
      });
    });
    await ready(page);
    await example(page,"fair-lock");
    const begin=page.getByRole("button",{name:"Order settings to find minima"});
    const refresh=page.getByRole("button",{name:"Refresh choices",exact:true});
    await begin.click();
    await page.getByLabel("Weak rank").fill("0");
    await page.getByLabel("Strong rank").fill("1");
    await page.locator("#compare-progress").click();
    const results=page.locator("#progress-comparison");
    await expect(results).toContainText("minimal among listed settings");
    await page.evaluate(()=>{window.dropGroups=true;});
    await refresh.click();
    await expect(page.locator("#progress-order")).toHaveCount(0);
    await expect(results).toHaveCount(0,{timeout:2500});
    await refresh.click();
    await expect(begin).toBeEnabled();
    await begin.evaluate(button=>{
      button.click();
      document.querySelector("#property").focus();
    });
    await expect(page.getByLabel("Weak rank")).toHaveValue("");
    await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
    await expect(page.locator("#property")).toBeFocused();
  });

  test("ordered fairness compares explicit ranks without replacing the phone witness", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page);
    await example(page,"fair-lock");
    await run(page,"violation");
    const order=page.locator("#progress-order");
    const report=page.locator("#progress-comparison");
    const compare=page.locator("#compare-progress");
    await order.getByRole("button",{name:"Order settings to find minima"}).click();
    await expect(page.locator("#order-instructions")).toBeFocused();
    await expect(page.getByLabel("Weak rank")).toBeInViewport();
    await expect(compare).toBeDisabled();
    const axis=order.getByRole("group",{name:"Axis 1"});
    const weak=axis.getByLabel("Weak rank");
    const strong=axis.getByLabel("Strong rank");
    await expect(weak).toHaveValue("");
    await axis.getByLabel("Axis name").pressSequentially("Acquisition");
    await weak.fill("0");
    await strong.fill("256");
    await expect(compare).toBeDisabled();
    await strong.fill("00");
    await expect(order).toContainText("repeats an earlier setting");
    await strong.fill("1");
    await compare.click();
    await expect(report).toContainText("Strong · holds in this scope · minimal among listed settings · Acquisition = 1");
    await expect(report).toContainText("Weak · violation · replay verified · not sufficient");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await order.getByRole("button",{name:"Add axis"}).click();
    await expect(report).toHaveCount(0);
    await expect(compare).toBeDisabled();
    const second=order.getByRole("group",{name:"Axis 2"});
    await second.getByLabel("Weak rank").fill("1");
    await second.getByLabel("Strong rank").fill("0");
    await compare.click();
    await expect(report).toContainText("Acquisition = 1, Axis 2 = 0");
    expect(await order.evaluate(el=>el.scrollWidth<=el.clientWidth)).toBe(true);
    await page.locator(".advanced summary").click();
    await page.locator("#work-limit").fill("0");
    await expect(report).toHaveCount(0);
    await expect(strong).toHaveValue("1");
    await compare.click();
    await expect(report).toContainText("not started · sufficiency unknown");
    await expect(report).not.toContainText("minimal among listed settings");
    await order.getByRole("button",{name:"Clear ordering"}).click();
    await expect(report).toHaveCount(0);
    await expect(compare).toBeEnabled();
    await order.getByRole("button",{name:"Order settings to find minima"}).click();
    await page.locator("#scenario").selectOption("Strong");
    await expect(axis).toHaveCount(0);
  });

  test("ordered fairness cannot cancel a running inspection or steal focus", async ({page}) => {
    await page.addInitScript(() => {
      const descriptor = Object.getOwnPropertyDescriptor(Worker.prototype, "onmessage");
      Object.defineProperty(Worker.prototype, "onmessage", {
        ...descriptor,
        set(listener) {
          if (!listener) return descriptor.set.call(this, listener);
          descriptor.set.call(this, function(event) {
            const message = JSON.parse(event.data);
            if (message.type === "result" && JSON.parse(message.response).report?.kind === "fairness_assumptions_v1") {
              window.finishInspection = () => listener.call(this, event);
            } else listener.call(this, event);
          });
        }
      });
    });
    await ready(page);
    await example(page,"fair-lock");
    await page.locator("#compare-progress").click();
    const select = page.getByRole("button",{name:"Select Weak in Query"});
    await expect(select).toBeEnabled();
    await page.locator("#relax-fairness").click();
    const failure=page.getByRole("button",{name:"Show failure · Baseline"});
    await expect(failure).toBeEnabled();
    await page.getByRole("button",{name:"Inspect fairness assumptions"}).click();
    await page.waitForFunction(() => window.finishInspection !== undefined);
    await expect(select).toBeDisabled({timeout:2000});
    await expect(failure).toBeDisabled({timeout:2000});
    await page.evaluate(() => window.finishInspection());
    await expect(page.locator("#assumption-report")).toContainText("4 distinct obligations");
    await expect(select).toBeEnabled();
    await expect(failure).toBeEnabled();
    await select.evaluate(button => {
      button.click();
      document.querySelector("#property").focus();
    });
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    await expect(page.locator("#property")).toBeFocused();
  });

  test("ordered fairness routes a fresh phone investigation to the violating scenario", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page);
    await example(page,"fair-lock");
    await page.locator("#scenario").selectOption("Strong");
    await page.locator("#property").selectOption("NoStarvation");
    await page.locator("#compare-heading").click();
    await page.locator('#compare-panel a[href="#progress-heading"]').click();
    await expect(page.locator("#progress-heading")).toBeInViewport();
    await page.locator("#compare-progress").click();
    const report = page.locator("#progress-comparison");
    await expect(report).toBeFocused();
    await expect(report).toContainText("A guarantee can still hold");
    await expect(report.getByText(/Strong · holds in this scope/)).toBeInViewport();
    await report.getByRole("button",{name:"Select Weak in Query"}).click();
    await expect(page.locator("#run")).toBeFocused();
    await expect(page.locator("#scenario")).toHaveValue("Weak");
    await expect(page.locator("#property")).toHaveValue("NoStarvation");
    await expect(page.locator("#verdict")).toHaveCount(0);
    await run(page,"violation");
    await page.getByRole("button",{name:"View witness",exact:true}).click();
    await expect(page.locator("#witness-heading")).toBeInViewport();
  });

  test("ordered fairness preserves the witness and rejects a genuine reply from another budget", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await page.addInitScript(() => {
      const descriptor = Object.getOwnPropertyDescriptor(Worker.prototype, "onmessage");
      Object.defineProperty(Worker.prototype, "onmessage", {
        ...descriptor,
        set(listener) {
          if (!listener) return descriptor.set.call(this, listener);
          descriptor.set.call(this, function(event) {
            const message = JSON.parse(event.data);
            if (message.type === "result" && JSON.parse(message.response).report?.kind === "fairness_comparison_v1") {
              if (window.swapComparison) {
                window.swapComparison = false;
                for (const key of ["response","presentation_sha256"]) message[key] = window.previousComparison[key];
                return listener.call(this, new MessageEvent("message",{data:JSON.stringify(message)}));
              }
              window.previousComparison = message;
            }
            listener.call(this, event);
          });
        }
      });
    });
    await ready(page);
    await example(page,"fair-lock");
    await run(page,"violation");
    const compare = page.getByRole("button",{name:"Check progress across scenarios",exact:true});
    const report = page.locator("#progress-comparison");
    await expect(page.locator("#progress-scope")).toContainText("Weak, Strong");
    await page.locator("#step-index").fill("3");
    await page.locator("#step-index").press("Tab");
    await compare.click();
    await expect(report).toContainText("Weak · violation · replay verified");
    await expect(report).toContainText("Strong · holds");
    await expect(report).toBeFocused();
    await expect(report.getByText(/Strong · holds in this scope/)).toBeInViewport();
    await report.getByRole("link",{name:"View open witness for Weak"}).click();
    await expect(page.locator("#witness-heading")).toBeInViewport();
    await expect(page.locator("#step-index")).toHaveValue("3");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await page.locator(".advanced summary").click();
    // Structural key syntax must not prevent a temporal comparison.
    await page.locator("#canonical-keys").fill("a,");
    await compare.click();
    await expect(report).toContainText("Weak · violation · replay verified");
    await page.locator("#work-limit").fill("0");
    await expect(report).toHaveCount(0);
    await page.evaluate(() => { window.swapComparison = true; });
    await compare.click();
    await expect(report).toContainText("did not match");
    await compare.click();
    await expect(report).toContainText("Checks incomplete");
    await expect(report).toContainText("Strong · not started");
    await expect(report).not.toContainText("holds");
  });

  test("inspect fairness before search, preserve a witness and distinguish cutoff", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page);
    await example(page,"fair-lock");
    const inspect = page.getByRole("button",{name:"Inspect fairness assumptions",exact:true});
    const report = page.locator("#assumption-report");
    await inspect.click({timeout:3500});
    await expect(report).toContainText("4 distinct obligations");
    await expect(report).toContainText("Weak · acquire(alice) · Declared in Weak");
    await page.locator("#run-coverage").click();
    const pending = page.locator("#pending-results");
    await expect(pending).toBeVisible();
    await expect(report).toContainText("Weak · acquire(alice)");
    expect(await pending.evaluate(el => Boolean(el.compareDocumentPosition(
      document.querySelector("#assumption-report")) & Node.DOCUMENT_POSITION_FOLLOWING))).toBe(true);
    await inspect.click();
    await expect(report).toContainText("continuously enabled");
    await expect(pending).toBeVisible();
    expect(await report.evaluate(el => {
      const item = document.createElement("li");
      item.textContent = "longAction".repeat(11);
      el.append(item);
      const fits = el.scrollWidth <= el.clientWidth;
      item.remove();
      return fits;
    })).toBe(true);
    await expect(page.locator("#verdict")).toHaveCount(0);
    await run(page,"violation");
    await page.locator("#step-index").fill("3");
    await page.locator("#step-index").press("Tab");
    await inspect.click();
    await expect(report).toContainText("Weak · release(bob)");
    await expect(page.locator("#step-index")).toHaveValue("3");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await page.locator("#scenario").selectOption("Strong");
    await expect(report).toHaveCount(0);
    await page.locator("#property").selectOption("NoStarvation");
    await inspect.click();
    await expect(report).toContainText("Strong · acquire(alice)");
    await expect(report).toContainText("Weak · release(alice)");
    await page.locator(".advanced summary").click();
    await page.locator("#work-limit").fill("0");
    await expect(report).toHaveCount(0);
    await inspect.click();
    await expect(report).toContainText("Inspection incomplete");
    await expect(report).not.toContainText("distinct obligations");
  });

  test("Fair Lock explains intermittent eligibility and links back to the replay", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page);
    await example(page,"fair-lock");
    await run(page,"violation");
    await page.locator("#explain-fairness").click();
    const heading = page.locator("#fairness-title");
    await expect(heading).toBeFocused({timeout:3000});
    await expect(heading).toBeInViewport({ratio:1});
    expect(await heading.evaluate(el => {
      const nav = document.querySelector(".investigation-links");
      return el.getBoundingClientRect().top >= nav.getBoundingClientRect().bottom;
    })).toBe(true);
    const panel = page.locator("#replay-fairness");
    await expect(panel).toContainText("Showing 4 of 4 grounded rules");
    const waiting = panel.locator("li").filter({hasText:"wait forever"});
    await expect(waiting).toHaveCount(1);
    await expect(waiting).toContainText("Weak · acquire(alice)");
    await expect(waiting).toContainText("Enabled at state 1");
    await expect(panel).toContainText("of 100000 additional work units");
    await expect(waiting).toContainText("After step 3 · The action relation allows no change of state.");
    await expect(waiting).toContainText("After step 6 · The action relation allows no change of state.");
    await expect(panel).toContainText("Guard is false · phase[c] == Critical");
    await expect(waiting).toContainText("Disabled at state 3");
    await expect(panel.locator("li").filter({hasText:"release(bob)"})).toContainText("Satisfied by step 4");
    expect(await panel.evaluate(el=>el.scrollWidth<=el.clientWidth)).toBe(true);
    for (const step of [3,6]) {
      await waiting.getByRole("button",{name:"Disabled by step "+step+" · acquire",exact:true}).click();
      await expect(page.locator("#step-index")).toHaveValue(String(step));
      await expect(page.locator("#selected-step")).toBeFocused();
      await expect(page.locator("#selected-step")).toContainText("bob");
    }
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

  test("Fair Lock returns to the same violation after comparing fairness on a phone", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page);
    await example(page,"fair-lock");
    await run(page,"violation");
    await page.locator("#explain-fairness").click();
    await expect(page.locator("#verdict")).toHaveText("Violation found · Replay validated");
    await page.getByRole("button",{name:"Disabled at state 3",exact:true}).first().click();
    await page.getByRole("button",{name:"Compare fairness assumptions"}).click();
    const alternative = page.locator("#contrast-alternative");
    await expect(alternative).toBeFocused();
    await expect(alternative).toBeInViewport();
    await expect(page.locator("#contrast-mode")).toHaveValue("fairness");
    await alternative.selectOption("Strong");
    await expect(page.locator("#stale-result")).toHaveCount(0);
    await expect(page.locator("#step-index")).toHaveValue("3");
    await page.locator("#run-contrast").click();
    const result = page.locator("#view-comparison");
    await expect(result).toHaveText("View comparison",{timeout:4000});
    await expect(result).toBeInViewport();
    await result.click();
    await expect(page.locator("#check-evidence")).toBeFocused();
    await expect(page.locator("#return-witness")).toBeInViewport();
    await expect(page.locator("#contrast-fairness")).toContainText("Enabled at 4 positions. Satisfied by 0 pairs.");
    await expect(page.locator("#contrast-alternative-verdict")).toContainText("Strong · holds");
    await page.locator("#return-witness").click();
    await expect(result).toHaveCount(0);
    await expect(page.locator("#step-index")).toHaveValue("3");
    await expect(page.locator("#replay-fairness")).toBeVisible();
  });

  test("a delayed fairness explanation respects a reader who moved on", async ({page}) => {
    await page.addInitScript(() => {
      // Hold one real replay reply. Release it after the reader has moved
      // focus, independently of machine speed or the worker's startup time.
      const descriptor = Object.getOwnPropertyDescriptor(Worker.prototype, "onmessage");
      Object.defineProperty(Worker.prototype, "onmessage", {
        ...descriptor,
        set(listener) {
          if (!listener) return descriptor.set.call(this, listener);
          descriptor.set.call(this, function(event) {
            const message = JSON.parse(event.data);
            if (message.type === "result" && JSON.parse(message.response).report?.fairness) {
              window.releaseFairness = () => listener.call(this, event);
            } else {
              listener.call(this, event);
            }
          });
        }
      });
    });
    await ready(page);
    await example(page,"fair-lock");
    await run(page,"violation");
    await page.locator("#explain-fairness").click();
    await page.waitForFunction(() => window.releaseFairness !== undefined);
    const selector = page.locator("#scenario");
    await selector.focus();
    await expect(selector).toBeFocused();
    await page.evaluate(() => window.releaseFairness());
    await expect(page.locator("#fairness-title")).toBeVisible();
    await page.evaluate(() => new Promise(done =>
      requestAnimationFrame(() => requestAnimationFrame(() => done()))));
    await expect(selector).toBeFocused();
  });

  test("a temporal replay with changed policy constants avoids an incompatible fairness shortcut", async ({page}) => {
    await ready(page);
    await example(page,"shortest-queue");
    await run(page,"violation");
    await page.locator("#explain-fairness").click();
    await expect(page.locator("#replay-fairness")).toBeVisible();
    await expect(page.locator("#compare-fairness")).toHaveCount(0,{timeout:2000});
    await page.locator("#compare-heading").click();
    await expect(page.locator("#contrast-mode")).toHaveValue("behavior");
    await page.locator("#contrast-alternative").selectOption("AnyTill");
    await page.locator("#run-contrast").click();
    await expect(page.locator("#contrast-alternative-verdict")).toContainText("AnyTill · holds");
  });

  test("a fairness comparison preflight diagnostic stays beside its own controls", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page);
    await example(page,"shortest-queue");
    await page.locator("#compare-heading").click();
    await page.locator("#contrast-mode").selectOption("fairness");
    await page.locator("#contrast-alternative").selectOption("AnyTill");
    await page.locator("#run-contrast").click();
    await expect(page.locator("#engine-error")).toContainText("changes the comparison scope or constants");
    const link = page.locator("#view-comparison");
    await expect(link).toHaveText("View comparison diagnostic",{timeout:3000});
    await link.click();
    await expect(page.locator("#engine-error")).toBeInViewport();
    await page.locator(".advanced summary").click();
    await page.locator("#solver").selectOption("owned");
    await expect(link).toHaveCount(0);
    await page.locator("#run").click();
    await expect(page.locator("#engine-error")).not.toContainText("changes the comparison scope or constants");
    await expect(page.locator("#engine-error")).toBeVisible();
    await expect(link).toHaveCount(0);
  });

  test("a lost fairness inventory in transit cannot make starvation look unconstrained", async ({page}) => {
    await page.context().route("**/pkg/engine-worker.js",async route=>{
      const worker=await route.fetch();
      const script=await worker.text();
      const send="self.postMessage(JSON.stringify(message))";
      expect(script).toContain(send);
      await route.fulfill({response:worker,body:script.replace(send,`{
        if(message.type==="result") {
          const data=JSON.parse(message.response);
          if(data.report?.fairness) {
            Object.assign(data.report.fairness,{grounded_rules:0,rules:[]});
            message.response=JSON.stringify(data);
          }
        }
        self.postMessage(JSON.stringify(message));
      }`)});
    });
    await ready(page);
    await example(page,"fair-lock");
    await run(page,"violation");
    await page.locator("#explain-fairness").click();
    await expect(page.locator("#engine-error")).toContainText("invalid replay evidence",{timeout:4000});
    await expect(page.locator("#replay-fairness")).toHaveCount(0);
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
          } else if (input.work_limit === "1000008") {
            delete report.disabling_edges;
          } else if (input.work_limit === "1000009") {
            report.disabling_edges.rules.find(row=>row.count===2).sources[0]=1;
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

    await expect(page.locator("#compare-fairness")).toHaveCount(0);
    const allowance = page.locator("#work-limit");
    await allowance.fill("1000000");
    await expect(page.locator("#stale-result")).toBeVisible();

    for (const limit of ["1000001", "1000002", "1000003", "1000004", "1000005", "1000006", "1000007", "1000008", "1000009"]) {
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
}

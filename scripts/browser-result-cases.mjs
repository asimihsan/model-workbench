import { registerRelaxationCases } from "./browser-relaxation.mjs";
import { registerFairnessCases } from "./browser-replay-fairness.mjs";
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

  test("reduced safety runs in place and opens the actual Rollback counterexample", async ({page})=>{
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/?example=rollback");
    const result=page.locator("#reduction-report");
    const button=page.locator("#run-reduction");
    const replay=page.locator("#replay-reduced");
    await page.locator("#scenario").selectOption("fifo");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    await button.press("Enter");
    await expect(result).toContainText("in fifo holds.");
    await expect(result).toContainText("6 representatives and 6 generated named edges");
    await expect(result).toBeFocused();
    await expect(replay).toHaveCount(0);
    await page.locator("#scenario").selectOption("reorderable");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    await expect(result).toHaveCount(0);
    await run(page,"violation");
    const original=await page.locator("#check-evidence").innerText();
    await button.click();
    await expect(result).toContainText("in reorderable failed.");
    await expect(result).toContainText("4 steps");
    expect(await page.locator("#check-evidence").innerText()).toBe(original);
    expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
    await replay.click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
    await expect(page.locator("#check-evidence")).toBeFocused();
    await page.locator(".advanced summary").click();
    await page.locator("#work-limit").fill("0");
    await button.click();
    await expect(result).toContainText("unresolved");
    await expect(replay).toHaveCount(0);
  });

  test("reduced safety refuses altered evidence and a genuine reply to another budget",async ({page})=>{
    await page.route("**/pkg/engine-worker.js",async route=>{
      const response=await route.fetch();
      const marker="JSON.parse(response); // Transport";
      const body=(await response.text()).replace(marker,`
        const input=JSON.parse(request.request);
        if(input.operation==="check_reduced_safety"){
          let replacement=response;
          if(++attempt===1){
            input.request.work_limit="4999999";
            replacement=session.execute(JSON.stringify(input));
          }else{
            const changed=JSON.parse(response);
            changed.report.trace="changed";
            replacement=JSON.stringify(changed);
          }
          send({type:"result",id,revision,response:replacement,presentation_sha256:session.presentation_sha256()});
          return;
        }
        JSON.parse(response); // Transport`);
      await route.fulfill({response,body:"let attempt=0;\n"+body});
    });
    await ready(page,"/?example=rollback");
    await page.locator("#scenario").selectOption("reorderable");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    for(const fault of ["budget","alteration"]){
      await page.locator("#run-reduction").click();
      await expect(page.locator("#run-reduction")).toBeEnabled();
      await expect(page.locator("#reduction-report"),fault).toContainText("does not match");
      await expect(page.locator("#replay-reduced")).toHaveCount(0);
    }
  });

  test("reduction planning keeps the witness and distinguishes eligibility from a verdict", async ({page})=>{
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/?example=rollback");
    const editor=page.locator(".cm-content");
    await editor.click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.insertText("model Delay { var seen: Bool var scratch: Bool init { not seen and not scratch } action deliver() when true { seen := true scratch := not scratch } invariant Missing = not seen scenario Local {} check Missing in Local }");
    await expect(page.locator("#property")).toHaveValue("Missing");
    await run(page,"violation");
    const button=page.locator("#plan-reduction");
    const result=page.locator("#reduction-report");
    await button.press("Enter");
    await expect(result).toBeFocused();
    await expect(result).toContainText("This plan gives no verdict");
    await expect(result).toContainText("Keep in the state key: seen.");
    await expect(result).toContainText("Leave out of the state key: scratch.");
    await expect(result).not.toContainText("Try Run check first.");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await expect(page.locator("#replay")).toBeEnabled();
    expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
    await page.locator(".advanced summary").click();
    await page.locator("#work-limit").fill("0");
    await expect(result).toHaveCount(0);
    await button.click();
    await expect(result).toContainText("Eligibility unresolved");
    await expect(result).not.toContainText("can start");
  });

  test("reduction planning distinguishes a variable named none from an empty list",async ({page})=>{
    await ready(page,"/?example=rollback");
    await page.locator(".cm-content").click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.insertText("model Bare { var none: Bool init { true } invariant Same = none == none scenario S {} check Same in S }");
    await expect(page.locator("#property")).toHaveValue("Same");
    await page.locator("#plan-reduction").click();
    const result=page.locator("#reduction-report");
    await expect(result).toContainText("Keep in the state key: none.");
    await expect(result).toContainText("Leave out of the state key: (no variables).");
    await expect(result).toContainText("Try Run check first.");
  });

  test("reduction planning explains Fair Lock and rejects a substituted plan", async ({page})=>{
    await page.context().route("**/pkg/engine-worker.js",async route=>{
      const response=await route.fetch();
      const text=await response.text();
      const marker="JSON.parse(response); // Transport";
      expect(text).toContain(marker);
      await route.fulfill({response,body:"let plans=0;\n"+text.replace(marker,`
        const input=JSON.parse(request.request);
        if (input.operation==="inspect_reduction" && ++plans===3) {
          input.request.work_limit="4999999";
          const other=session.execute(JSON.stringify(input));
          send({type:"result",id,revision,response:other,presentation_sha256:session.presentation_sha256()});
          return;
        }
        if (input.operation==="inspect_reduction" && plans===4) {
          const malformed={report:{},error:{message:"Reduced search can start."}};
          send({type:"result",id,revision,response:JSON.stringify(malformed)});
          return;
        }
        if (input.operation==="inspect_reduction" && plans===5) {
          const diagnostic={ok:false,error:{kind:"cutoff",message:"Plan too large",span:null}};
          send({type:"result",id,revision,response:JSON.stringify(diagnostic)});
          return;
        }
        if (input.operation==="inspect_reduction" && plans===2) {
          const altered=JSON.parse(response);
          altered.report.decision={status:"ready",required_state:[],omitted_state:[]};
          send({type:"result",id,revision,response:JSON.stringify(altered),presentation_sha256:session.presentation_sha256()});
          return;
        }
        JSON.parse(response); // Transport`)});
    });
    await ready(page,"/?example=fair-lock");
    await page.locator("#scenario").selectOption("Weak");
    await page.locator("#property").selectOption("MutualExclusion");
    const result=page.locator("#reduction-report");
    await page.locator("#plan-reduction").click();
    await expect(result).toContainText("Action acquire uses a relational transition");
    for (const fault of ["stale digest","other allowance","contradictory diagnostic"]) {
      await page.locator("#plan-reduction").click();
      await expect(page.locator("#plan-reduction")).toBeEnabled();
      await expect(result,fault).toContainText("does not match");
      await expect(result,fault).not.toContainText("can start");
    }
    await page.locator("#plan-reduction").click();
    await expect(result).toContainText("Could not plan this search (Cutoff). Plan too large");
    await run(page,"holds");
    await page.locator("#property").selectOption("NoStarvation");
    await expect(result).toHaveCount(0);
    await expect(page.locator("#plan-reduction")).toHaveCount(0);
  });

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

  registerRelaxationCases({test, expect, ready, example, run});
  registerFairnessCases({test, expect, ready, example, run});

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

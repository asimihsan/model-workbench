import {rejectUnboundLesson} from "./site-lesson-receipts.mts";
import assert from "node:assert/strict";
import fs from "node:fs/promises";

// These changes are test inputs. Keep the learner's page free of worked answers.
export async function investigateTopUp(page, expect, origin, mount) {
  await page.goto(origin+mount+"docs/top-up/");
  const lab = page.locator("#fare-lab");
  const editor = lab.locator("textarea");
  const query = lab.locator("#fare-query");
  const status = lab.getByRole("status");
  const trace = lab.locator("pre");
  const preview = page.locator(".page-copy details");
  const run = async message => {
    await lab.locator("#fare-check").click();
    await expect(status).toContainText(message, {timeout:15000});
  };
  const original = await fs.readFile(new URL("../site/docs/_static/top-up.model",import.meta.url),"utf8");
  await expect(editor).toHaveValue(original);
  const check = lab.locator("#fare-check");
  const stop = lab.locator("#fare-stop");
  const worker = "**/workbench/tool-worker.js";
  let release;
  const pending = new Promise(resolve => { release = resolve; });
  await page.route(worker, async route => {
    await pending;
    await route.continue().catch(() => {});
  });
  try {
    await check.focus();
    await check.press("Enter");
    await expect(check).toBeFocused({timeout:1500});
    await page.keyboard.press("Tab");
    await expect(stop).toBeFocused();
    await stop.press("Enter");
    await expect(status).toContainText("Stopped");
    await expect(check).toBeFocused();
    await check.press("Enter");
    await stop.focus();
  } finally {
    release();
    await page.unroute(worker);
  }
  await expect(status).toContainText("OneFare · holds",{timeout:15000});
  await expect(check).toBeFocused();
  await expect(preview).toBeVisible();
  await query.fill("Paid");
  await expect(preview).toBeHidden();
  await run("Paid · found");
  await expect(status).toContainText("Replay verified");
  await expect(trace).toContainText("1. complete · credit = Once");
  for (const field of ["action","property","work"])
    await rejectUnboundLesson(page,expect,check,lab,trace,field);
  await lab.locator("#fare-limit").check();
  await expect(trace).toBeHidden();
  await run("inconclusive");
  await lab.locator("#fare-limit").uncheck();
  // With a free setting, the completed instance includes a binding that
  // the selected scenario leaves open. The paid witness chooses allowed.
  const choices = original.replace("  var credit","  const allowed: Bool\n  var credit")
    .replace("Paid = screen","Paid = allowed and screen")
    .replace("credit != Twice","credit != Twice and allowed");
  await editor.fill(choices);
  await run("Paid · found");
  await expect(status).toContainText("Replay verified");
  await query.fill("OneFare");
  await run("OneFare · violation");
  // Supply the genuine passing configuration to a worker behind the
  // lesson's back. It must never label this as full-scenario safety.
  await page.evaluate(async source=>{
    const {executeTool} = await import(new URL("../../workbench/webmcp.js",location.href));
    const paid = await executeTool("check_verified",{source,scenario:"Kiosk",
      property:"Paid",solver:"auto",work_limit:"5000000"});
    if (!paid.report.instance_artifact) throw Error("Missing paid configuration");
    window.pinTest = {post:Worker.prototype.postMessage};
    Worker.prototype.postMessage = function(input,...args) {
      if (input?.operation === "check_verified") {
        // Keep the original question for the test digest. The lesson
        // must independently reject the real pinned result.
        this.question = JSON.stringify(input);
        this.substitution = window.pinTest;
        input = {...input,instance:paid.report.instance_artifact};
        this.addEventListener("message",({data})=>{
          window.pinTest.verdict = data.report?.result.verdict;
          window.pinTest.reason = data.report?.result.solver.reason;
        });
      }
      return window.pinTest.post.call(this,input,...args);
    };
  },choices);
  try {
    await run("Could not verify");
    assert.equal(await page.evaluate(()=>window.pinTest.refreshed),true);
    assert.deepEqual(await page.evaluate(()=>[window.pinTest.verdict,window.pinTest.reason]),
      ["holds","pinned_configuration"]);
    await expect(trace).toBeHidden();
    await expect(preview).toBeHidden();
  } finally {
    await page.evaluate(()=>{Worker.prototype.postMessage=window.pinTest.post;delete window.pinTest;});
  }
  await editor.fill("model Incomplete {");
  await run("Could not check this model");
  const operation = "credit := if credit == NoneYet then Once else Twice";
  const changed = original.replace("  invariant", `  action lostReply() when screen == Waiting {
    ${operation}
    screen := TimedOut
  }
  invariant`);
  await editor.fill(changed);
  await query.fill("OneFare");
  await run("OneFare · violation");
  await expect(status).toContainText("Replay verified");
  await expect(trace).toContainText("1. lostReply · credit = Once, screen = TimedOut");
  await expect(trace).toContainText("2. retry · credit = Once, screen = Waiting");
  await expect(trace).toContainText("3. complete · credit = Twice");
  await expect(preview).toBeHidden();
  // A durable record for this single paid order changes atomically with the fare.
  // Distinguish a retry of an applied order from a retry after a lost request.
  const repaired = changed.replaceAll(operation, "credit := if credit == NoneYet then Once else credit")
    .replace("  init", "  var creditedAtRetry: Bool\n  init")
    .replace("init {", "init { not creditedAtRetry and")
    .replace("retried := true", "creditedAtRetry := credit == Once\n    retried := true")
    .replace("  scenario", `  predicate RequestLost = retried and not creditedAtRetry and Paid
  predicate ReplyLost = retried and creditedAtRetry and Paid
  predicate NoFare = retried and screen == TimedOut and credit == NoneYet
  scenario`)
    .replace("  check", `  find reachable RequestLost in Kiosk
  find reachable ReplyLost in Kiosk
  find reachable NoFare in Kiosk
  check`);
  await editor.fill(repaired);
  await run("OneFare · holds");
  for (const [name, first, last] of [
    ["RequestLost", "timeout", "complete · credit = Once"],
    ["ReplyLost", "lostReply", "complete · credit = Once"],
    ["NoFare", "timeout", "timeout · credit = NoneYet"],
  ]) {
    await query.fill(name);
    await run(name+" · found");
    await expect(trace).toContainText("1. "+first+" ·");
    await expect(trace).toContainText("3. "+last);
  }
  await expect(preview).toBeHidden();
  await lab.locator("#fare-reset").click();
  await expect(editor).toHaveValue(original);
  await expect(trace).toBeHidden();
  await expect(query).toHaveValue("OneFare");
  assert(await page.evaluate(()=>document.documentElement.scrollWidth<=window.innerWidth+1));
}

import { readFileSync } from "node:fs";

import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {ReductionRequest} from "@workbench/reduction-request";

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  ready(page: Page, route: string): Promise<void>;
  run(page: Page, outcome: string): Promise<void>;
}

const alternateBudget = "4999999" satisfies ReductionRequest["request"]["work_limit"];
const otherClasses: ReductionRequest["request"]["classes"] = [];

export function registerReductionCases({test, expect, ready, run}: Hooks) {
  test("reduced safety pages long groups without losing earlier choices",async ({page})=>{
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/?example=rollback");
    const sort="Reviewer".repeat(21);
    const members=Array.from({length:34},(_,i)=>"Reviewer"+i).join(", ");
    await page.locator(".cm-content").click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.insertText(`model Votes { enum ${sort} { ${members} } var v: ${sort} init { true } invariant Same = v == v scenario S {} check Same in S }`);
    await expect(page.locator("#property")).toHaveValue("Same");
    const groups=page.locator("#identity-groups");
    await groups.locator("summary").click();
    await expect(groups.getByRole("checkbox")).toHaveCount(32);
    await groups.getByLabel("Reviewer0",{exact:true}).check();
    await expect(page.locator("#run-reduction")).toBeDisabled();
    await expect(page.locator("#group-issue")).toContainText(sort);
    expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
    const next=groups.getByRole("button",{name:"Next identities",exact:true});
    await expect(next).toBeEnabled();
    await next.click();
    await expect(next).toBeDisabled();
    await expect(groups.getByRole("checkbox")).toHaveCount(2);
    await groups.getByLabel("Reviewer33",{exact:true}).check();
    await expect(page.locator("#run-reduction")).toBeEnabled();
    expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
    await page.locator("#plan-reduction").click();
    await expect(page.locator("#reduction-report")).toContainText("enum with more than 32 values");
    await groups.getByText("Previous identities").click();
    await expect(groups.getByLabel("Reviewer0",{exact:true})).toBeChecked();
    await groups.getByText("Clear all groups").click();
    await expect(groups.getByLabel("Reviewer0",{exact:true})).not.toBeChecked();
  });

  test("reduced safety rejects genuine replies for other groups and an older inventory",async ({page})=>{
    await page.route("**/pkg/engine-worker.js",async route=>{
      const response=await route.fetch();
      const marker="const response = session.execute(request.request);";
      const original=await response.text();
      expect(original).toContain(marker);
      const body=original.replace(marker,`
        const input=JSON.parse(request.request);
        if(input.source?.startsWith("model Peers")){
          if(input.operation==="describe" && ++reads>1) input.source=input.source.replace("A, B, C","A, X, Y");
          if(input.operation==="inspect_reduction" || input.operation==="check_reduced_safety")
            input.request.classes=${JSON.stringify(otherClasses)};
        }
        const response=session.execute(JSON.stringify(input));`);
      expect(body).toContain("++reads");
      await route.fulfill({response,body:"let reads=0;\n"+body});
    });
    await ready(page,"/?example=rollback");
    await page.locator(".cm-content").click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.insertText("model Peers { enum Peer { A, B, C } var p: Peer init { true } invariant Same = p == p scenario S {} check Same in S }");
    await expect(page.locator("#property")).toHaveValue("Same");
    const groups=page.locator("#identity-groups");
    await groups.locator("summary").click();
    for(const name of ["B","C"]) await groups.getByLabel(name,{exact:true}).check();
    for(const op of ["plan","run"]){
      await page.locator("#"+op+"-reduction").click();
      await expect(page.locator("#reduction-report")).toContainText(op==="plan"?"plan does not match":"check does not match");
    }
    await page.getByRole("button",{name:"Refresh choices",exact:true}).click();
    await expect(groups).toHaveCount(0);
    await expect(page.locator("#reduction-report")).toHaveCount(0);
  });

  test("reduced safety teaches which review identities can trade places",async ({page})=>{
    await ready(page,"/?example=review-receipt");
    await expect(page.locator("#property")).toHaveValue("RecordedMatchesEndorsement");
    const report=page.locator("#reduction-report");
    const groups=page.locator("#identity-groups");
    const choose=(name: string)=>groups.getByRole("checkbox",{name,exact:true}).check();
    const plan=page.locator("#plan-reduction");
    const check=page.locator("#run-reduction");
    await check.click();
    await expect(report).toContainText("9 representatives");
    await groups.locator("summary").click();
    await choose("FirstReviewer");
    await choose("SecondReviewer");
    await plan.click();
    const receipt="Certified Reviewer group: FirstReviewer, SecondReviewer.";
    await expect(report).toContainText(receipt);
    await check.click();
    await expect(report).toContainText("5 representatives");
    await expect(report).toContainText(receipt);
    await choose("Author");
    await plan.click();
    await expect(report).toContainText("could not certify");
    await expect(report).not.toContainText("Certified Reviewer group");
    await page.locator(".cm-content").click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.insertText("model Signatures { enum Person { Author, A, B } var signed: Set<Person> init { signed == {Author} } action retain() when true { signed := signed } invariant Signed = Author in signed scenario S {} check Signed in S }");
    await expect(page.locator("#property")).toHaveValue("Signed");
    if (!await groups.getByRole("checkbox",{name:"A",exact:true}).isVisible()) await groups.locator("summary").click();
    await choose("A");
    await choose("B");
    await plan.click();
    await expect(report).toContainText("Clear the groups to try projection alone");
    await expect(report).not.toContainText("Certified Person group");
  });

  test("reduced safety distinguishes a proposed identity swap from a certified one",async ({page})=>{
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/?example=rollback");
    await page.locator(".cm-content").click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.insertText("model Peers { enum Peer { A, B, C } var p: Peer init { p == A } action pick(x: Peer) when true { p := x } invariant Same = p == p invariant NeverA = p != A scenario S {} check Same in S check NeverA in S }");
    await expect(page.locator("#property")).toHaveValue("Same");
    const groups=page.locator("#identity-groups");
    const box=(name: string)=>groups.getByRole("checkbox",{name,exact:true});
    const report=page.locator("#reduction-report");
    const plan=page.locator("#plan-reduction");
    const check=page.locator("#run-reduction");
    await groups.locator("summary").click();
    await box("B").press("Space");
    await expect(box("B")).toBeFocused();
    await expect(check).toBeDisabled();
    await box("A").check();
    await plan.click();
    await expect(report).toContainText("Reduced search unavailable");
    await box("A").uncheck();
    await expect(report).toHaveCount(0);
    await box("C").check();
    await plan.click();
    await expect(report).toContainText("Reduced search can start");
    await expect(report).not.toContainText("no symmetry classes");
    await check.click();
    await expect(report).toContainText("Same in S holds.");
    await expect(report).toContainText("2 representatives");
    await expect(report).toContainText("Peer group: B, C");
    await page.locator("#property").selectOption("NeverA");
    await expect(box("C")).not.toBeChecked();
    await box("C").check();
    await box("B").check();
    await check.click();
    await expect(report).toContainText("NeverA in S failed.");
    await expect(report).toContainText("Peer group: B, C");
    await page.locator("#replay-reduced").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
    expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  });

  test("reduced safety replays its own bytes without an ordinary witness and stops one unit short", async ({page})=>{
    await page.route("**/pkg/engine-worker.js",async route=>{
      const response=await route.fetch();
      const marker="JSON.parse(response);";
      const original=await response.text();
      expect(original).toContain(marker);
      const body=original.replace(marker,`
        const input=JSON.parse(request.request);
        if(input.operation==="check_reduced_safety") reduced=JSON.parse(response).report.trace;
        if(input.operation==="replay" && (!reduced || input.trace!==reduced))
          throw new Error("Replay did not receive the reduced witness");
        JSON.parse(response);`);
      expect(body).toContain("Replay did not receive");
      await route.fulfill({response,body:"let reduced;\n"+body});
    });
    await ready(page,"/?example=rollback");
    await page.locator("#scenario").selectOption("reorderable");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    const button=page.locator("#run-reduction");
    const result=page.locator("#reduction-report");
    await button.click();
    await expect(result).toContainText("4 steps");
    const paidWork = (await result.innerText()).match(/Used (\d+) of/)?.[1];
    if (paidWork === undefined) throw Error("Missing paid work for reduced replay");
    const used = Number(paidWork);
    await page.locator("#replay-reduced").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
    await page.locator(".advanced summary").click();
    await page.locator("#work-limit").fill(String(used-1));
    await button.click();
    await expect(result).toContainText("unresolved. Search stopped during counterexample replay.");
    await expect(page.locator("#replay-reduced")).toHaveCount(0);
  });

  test("reduced safety keeps long identifiers readable on phones",async ({page})=>{
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/?example=rollback");
    const name="ConvergedWhenQuiescent".repeat(8);
    const source=readFileSync(new URL("../examples/rollback/rollback.model",import.meta.url),"utf8")
      .replaceAll("ConvergedWhenQuiescent",name);
    await page.locator(".cm-content").click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.insertText(source);
    await page.locator("#scenario").selectOption("reorderable");
    await page.locator("#property").selectOption(name);
    await page.locator("#run-reduction").click();
    await expect(page.locator("#reduction-report")).toContainText(name+" in reorderable failed.");
    expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  });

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
      const marker="JSON.parse(response);";
      const original=await response.text();
      expect(original).toContain(marker);
      const body=original.replace(marker,`
        const input=JSON.parse(request.request);
        if(input.operation==="check_reduced_safety"){
          let replacement=response;
          if(++attempt===1){
            input.request.work_limit=${JSON.stringify(alternateBudget)};
            replacement=session.execute(JSON.stringify(input));
          }else{
            const changed=JSON.parse(response);
            changed.report.trace="changed";
            replacement=JSON.stringify(changed);
          }
          send({type:"result",id,revision,response:replacement,presentation_sha256:session.presentation_sha256()});
          return;
        }
        JSON.parse(response);`);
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
      const marker="JSON.parse(response);";
      expect(text).toContain(marker);
      await route.fulfill({response,body:"let plans=0;\n"+text.replace(marker,`
        const input=JSON.parse(request.request);
        if (input.operation==="inspect_reduction" && ++plans===3) {
          input.request.work_limit=${JSON.stringify(alternateBudget)};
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
        JSON.parse(response);`)});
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
}

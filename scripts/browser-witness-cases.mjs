import {registerShorteningCases} from "./browser-shorten-cases.mts";
import {registerArtifactCases} from "./browser-artifact-cases.mts";
import {registerReplayDisplayCases} from "./browser-replay-display-cases.mts";

export function registerWitnessCases({test, expect, ready, run}) {
  registerShorteningCases({test, expect, ready, run});
  registerArtifactCases({test, expect, ready, run});

  test("late sticky navigation measurement keeps the focused lease guide readable", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await page.addInitScript(()=>{
      const Native = window.ResizeObserver;
      window.ResizeObserver = class extends Native {
        constructor(update) {
          super((entries,observer)=>{
            if (entries.some(e=>e.target.matches(".investigation-links")) && !window.navigationReleased) {
              window.measureNavigation = ()=>{ window.navigationReleased = true; update(entries,observer); };
            } else update(entries,observer);
          });
        }
      };
    });
    await ready(page, "/nested/workbench/?example=fencing#handoff-guide");
    await expect(page.locator("#handoff-guide")).toBeFocused();
    await page.waitForFunction(()=>typeof window.measureNavigation === "function");
    const gap = await page.evaluate(async ()=>{
      window.measureNavigation();
      await new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)));
      return document.querySelector("#handoff-guide summary").getBoundingClientRect().top -
        document.querySelector(".investigation-links").getBoundingClientRect().bottom;
    });
    expect(gap).toBeGreaterThanOrEqual(0);
  });

  test("lease guide deep link starts at the snapshot only on initial load", async ({page}) => {
    const guide = page.locator("#handoff-guide");
    for (const width of [360, 768, 390]) {
      await page.setViewportSize({width,height:844});
      await ready(page, "/nested/workbench/?example=fencing#handoff-guide");
      await expect(guide).toBeFocused();
      await expect(guide.locator("summary")).toBeInViewport();
      const clearance = await guide.locator("summary").evaluate(async el => {
        await new Promise(resolve => requestAnimationFrame(()=>requestAnimationFrame(resolve)));
        return el.getBoundingClientRect().top -
          document.querySelector(".investigation-links").getBoundingClientRect().bottom;
      });
      expect(clearance, "Guide below sticky navigation at " + width).toBeGreaterThanOrEqual(0);
    }
    await expect(guide.getByRole("button",{name:"1. Read a snapshot"})).toHaveAttribute("aria-pressed","true");
    await expect(page.locator("#property")).toHaveValue("GrantAloneIsNotFence");
    await page.locator("#example").selectOption("rollback");
    await expect(guide).toHaveCount(0);
    await page.locator("#example").selectOption("fencing");
    await expect(page.locator("#property")).toHaveValue("NoStaleWrites");
    await expect(guide).toHaveJSProperty("open",false);
  });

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
      await expect(prompt).toContainText(verdict[0].toUpperCase()+verdict.slice(1)+".");
      await expect(guide.locator("#guide-run")).toBeFocused();
      if (property === "NewOwnerWrote") await expect(prompt).toContainText("Was Two already acknowledged?");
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

  test("lease guide keeps pins explicit and separates diagnostics from evidence", async ({page}) => {
    await ready(page,"/?example=fencing");
    await page.getByRole("link",{name:"Lease guide"}).click();
    const guide = page.locator("#handoff-guide");
    const start = guide.locator("#guide-run");
    const prompt = guide.getByRole("status");
    await guide.getByRole("button",{name:"2. Check the delivery"}).click();
    await start.click();
    await expect(prompt).toContainText("last two states");
    await page.locator("#use-configuration").click();
    await expect(start).toBeDisabled();
    await expect(prompt).toContainText("A pin restricts");
    await guide.getByRole("button",{name:"6. Forget on restart"}).click();
    await expect(start).toBeDisabled();
    await expect(page.locator("#clear-pin")).toBeEnabled();
    await page.locator("#clear-pin").click();
    await expect(start).toBeEnabled();
    await page.locator(".advanced summary").click();
    await page.locator("#solver").selectOption("owned");
    await start.click();
    await expect(prompt).toContainText("Read the diagnostic");
    await expect(page.locator("#engine-error")).toBeVisible();
    await expect(page.locator("#verdict")).toHaveCount(0);
    await page.locator("#solver").selectOption("auto");
    await page.locator("#property").selectOption("Defined");
    await expect(start).toBeDisabled();
    await expect(prompt).toContainText("Choose a question");
    await expect(page.locator("#run")).toBeEnabled();
    await guide.getByRole("button",{name:"6. Forget on restart"}).click();
    await start.click();
    await expect(prompt).toContainText("Find restart");
  });

  registerReplayDisplayCases({test, expect, ready, run});
}

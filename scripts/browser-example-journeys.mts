import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import {tracePayload} from "./browser-saved-artifacts.mts";

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  ready(page: Page, route?: string): Promise<void>;
  example(page: Page, name: string): Promise<void>;
  run(page: Page, outcome: string): Promise<void>;
  source(name: string): string;
  openSource(page: Page, source: string): Promise<void>;
}

export function registerExampleJourneys({test, expect, ready, example, run, source, openSource}: Hooks) {
  test("Ben-Or distinguishes two-round agreement from finality", async ({page}) => {
    await ready(page, "/?example=ben-or");
    await expect(page.locator("#example")).toHaveValue("ben-or");
    await expect(page.locator("#scenario")).toHaveValue("RelaxedDecision");
    await expect(page.locator("#property")).toHaveValue("Agreement");
    for (const scenario of ["OriginalDecisionSchedule", "OriginalEndorsementSchedule"]) {
      await page.locator("#scenario").selectOption(scenario);
      await page.locator("#property").selectOption("Agreement");
      await run(page, "holds");
      await expect(page.locator("#evidence-interpretation")).toContainText("chosen two-round schedule");
      await page.locator("#property").selectOption("Finality");
      await run(page, "holds");
      await page.locator("#property").selectOption("FirstRoundDecision");
      await run(page, "unreachable");
    }
    for (const scenario of ["RelaxedDecision", "RelaxedEndorsement"]) {
      await page.locator("#scenario").selectOption(scenario);
      for (const property of ["Agreement", "Finality"]) {
        await page.locator("#property").selectOption(property);
        await run(page, "violation");
        const download = page.waitForEvent("download");
        await page.locator("#save-trace").click();
        const trace = tracePayload(readFileSync(await (await download).path(), "utf8"));
        expect(trace).toMatchObject({scenario, property});
        expect(trace.witness.steps).toHaveLength(property === "Agreement" ? 26 : 27);
        await page.locator("#replay").click();
        await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
        for (const [index, decision] of [["26", "A: Zero, B: One"], ["27", "A: One, B: One"]] as const) {
          if (index === "27" && property === "Agreement") break;
          await page.locator("#step-index").fill(index);
          await page.locator("#step-index").press("Tab");
          await expect(page.locator("#selected-step")).toContainText(index + ". ");
          const state = page.locator(".witness details").filter({hasText: "Full state"});
          const values = state.locator("dl");
          if (!(await values.isVisible())) await state.locator("summary").click();
          const decisions = values.getByText("decision", {exact: true}).locator("xpath=following-sibling::dd[1]");
          await expect(decisions).toContainText(decision);
        }
      }
    }
    await page.locator("#scenario").selectOption("RepeatedDecision");
    await page.locator("#property").selectOption("MatchingRepeat");
    await run(page, "found");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
    await page.locator("#property").selectOption("Finality");
    await run(page, "holds");
  });

  test("print shop distinguishes bookmark safety from progress", async ({page}) => {
    await ready(page);
    await example(page, "print-shop");
    await run(page, "found");
    await page.locator("#scenario").selectOption("ReadThrough");
    await page.locator("#property").selectOption("NoSkippedPage");
    await run(page, "holds");
    await page.locator("#property").selectOption("AllOrdersPrinted");
    await run(page, "violation");
  });

  test("rollback inheritance preserves convergence and the reordered witness", async ({page}) => {
    await ready(page);
    await example(page, "rollback");
    for (const [scenario, outcome] of [["fifo", "holds"], ["reorderable", "violation"]] as const) {
      await page.locator("#scenario").selectOption(scenario);
      await page.locator("#property").selectOption("Quiescent");
      await run(page, "found");
      await page.locator("#property").selectOption("ConvergedWhenQuiescent");
      await run(page, outcome);
    }
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
  });

  test("durable inbox preserves split-write failure and crash recovery", async ({page}) => {
    await ready(page);
    await example(page, "durable-inbox");
    await run(page, "holds");
    await page.locator("#scenario").selectOption("Split");
    await page.locator("#property").selectOption("AtMostOnce");
    await run(page, "violation");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
    await page.locator("#scenario").selectOption("Safe");
    for (const property of ["CrashBeforeAck", "RecoveredBoth"]) {
      await page.locator("#property").selectOption(property);
      await run(page, "found");
      await page.locator("#replay").click();
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
    }
  });

  for (const [id, scenario, property, depth] of [
    ["rollback", "reorderable", "ConvergedWhenQuiescent", 4],
    ["durable-inbox", "Split", "AtMostOnce", 5],
  ] as const) {
    test(`example expectation annotations preserve the ${id} browser witness`, async ({page}) => {
      const model = source(id);
      const query = `check ${property} in ${scenario}`;
      expect(model.split(query)).toHaveLength(2);
      const witnesses = [];
      await ready(page);
      for (const suffix of ["", " expect violation", " expect holds"]) {
        const annotated = model.replace(query, query + suffix);
        await openSource(page, annotated);
        await page.locator("#scenario").selectOption(scenario);
        await page.locator("#property").selectOption(property);
        await run(page, "violation");
        const saved = page.waitForEvent("download");
        await page.locator("#save-trace").click();
        const download = await saved;
        const trace = tracePayload(readFileSync(await download.path(), "utf8"));
        expect(trace["source_sha256"]).toBe(createHash("sha256").update(annotated).digest("hex"));
        witnesses.push(trace.witness);
        await page.locator("#replay").click();
        await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
      }
      assert(witnesses[0], "Expected the unannotated browser witness");
      expect(witnesses[0].steps).toHaveLength(depth);
      expect(witnesses[1]).toEqual(witnesses[0]);
      expect(witnesses[2]).toEqual(witnesses[0]);
    });
  }

  test("photo submission separates capture time from append position", async ({page}) => {
    await ready(page);
    await example(page, "photo-submission");
    await run(page, "violation");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
    await page.locator("#property").selectOption("AlbumComplete");
    await run(page, "found");
    await page.locator("#property").selectOption("SplitImportComplete");
    await run(page, "unreachable");
    await page.locator("#scenario").selectOption("AppendPositionCursor");
    await page.locator("#property").selectOption("NoSubmittedPhotoBehindCursor");
    await run(page, "holds");
    await page.locator("#property").selectOption("AlbumComplete");
    await run(page, "found");
    await page.locator("#property").selectOption("SplitImportComplete");
    await run(page, "found");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
  });

  test("room four recovers after the wrong doctor refuses the patient", async ({page}) => {
    await ready(page);
    await example(page, "room-four");
    await page.locator("#scenario").selectOption("NameAtTheDoor");
    await page.locator("#property").selectOption("SeenAfterHillRefuses");
    await run(page, "found");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
    await page.locator("#scenario").selectOption("MoveDuringWalk");
    await page.locator("#property").selectOption("SeenAfterHillRefuses");
    await run(page, "unreachable");
  });

  test("copied logbook isolates the bookmark guard", async ({page}) => {
    await ready(page);
    await example(page, "copied-logbook");
    await page.locator("#scenario").selectOption("AllFaults");
    await page.locator("#property").selectOption("NoPageSkipped");
    await run(page, "violation");
    await page.locator("#scenario").selectOption("PreviousPageKnown");
    await page.locator("#property").selectOption("NoPageSkipped");
    await run(page, "holds");
  });

  test("shortest queue distinguishes a joinable queue from service", async ({page}) => {
    await ready(page);
    await example(page, "shortest-queue");
    await page.locator("#scenario").selectOption("NeverRopeAll");
    await page.locator("#property").selectOption("OnlyBrokenTillJoinable");
    await run(page, "found");
    await page.locator("#property").selectOption("ShopperIsServed");
    await run(page, "holds");
  });

  test("library enrollment separates membership from opening the bulletin", async ({page}) => {
    await ready(page);
    await example(page, "library-enrollment");
    await run(page, "found");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
    await page.locator("#scenario").selectOption("ForeignBookmark");
    await page.locator("#property").selectOption("BookmarkWithinBulletin");
    await run(page, "violation");
    await page.locator("#scenario").selectOption("SnapshotOnOpen");
    await page.locator("#property").selectOption("NoOwedAnnouncementSkipped");
    await run(page, "violation");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome", "valid_replay");
    await page.locator("#property").selectOption("ReadAfterOpening");
    await run(page, "found");
  });

  test("startup generate/save/pin/safety/liveness/unsafe/replay uses one configuration", async ({page}) => {
    await ready(page);
    const queryBar=page.getByRole("region",{name:"Choose a model query"});
    const scenario=queryBar.getByRole("combobox",{name:"Scenario",exact:true});
    const property=queryBar.getByRole("combobox",{name:"Property",exact:true});
    await expect(queryBar.getByRole("combobox",{name:"Example",exact:true})).toHaveValue("startup");
    await run(page,"instance_found");
    const saved = page.waitForEvent("download");
    await page.locator("#save-configuration").click();
    const download=await saved;
    const artifact=readFileSync(await download.path(),"utf8");
    const configuration: unknown = JSON.parse(artifact);
    assert(configuration && typeof configuration === "object" && "version" in configuration,
      "Expected a versioned configuration artifact");
    expect(configuration.version).toBe(1);
    await page.locator("#use-configuration").click();
    await expect(page.locator("#pin-status")).toContainText("Configuration pinned");
    await expect(page.locator("#stale-result")).toContainText("Earlier inputs");
    await property.selectOption("RunningDependencies");
    await run(page,"holds");
    await expect(page.locator("#stale-result")).toHaveCount(0);
    await property.selectOption("EventuallyStarted");
    await run(page,"holds");
    await property.selectOption("UnsafeRunningDependencies");
    await run(page,"violation");
    await page.locator(".step-navigation button").last().click();
    await expect(page.locator("#selected-step")).toContainText("unsafeStart");
    const traceDownload=page.waitForEvent("download");
    await page.locator("#save-trace").click();
    const traceFile=await traceDownload;
    const trace=readFileSync(await traceFile.path(),"utf8");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
    await page.locator("#trace-file").setInputFiles({name:"trace.json",mimeType:"application/json",buffer:Buffer.from(trace)});
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
    await page.locator("#clear-pin").click();
    await expect(page.locator("#pin-status")).toContainText("No configuration pinned");
    await page.locator("#instance-file").setInputFiles({name:"instance.json",mimeType:"application/json",buffer:Buffer.from(artifact)});
    await expect(page.locator("#pin-status")).toContainText("Configuration pinned");
    await scenario.selectOption("Unfair");
    await property.selectOption("EventuallyStarted");
    await run(page,"violation");
    await expect(page.locator("#selected-solver")).toContainText("Pinned configuration");
    await expect(page.getByText("Generation: pinned · Coverage: labeled",{exact:true})).toBeVisible();
    await expect(page.locator("#lasso")).toContainText("loop starts");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");

    await page.setViewportSize({width:390,height:844});
    await page.locator("#source-file").setInputFiles({
      name:"fair-lock.model", mimeType:"text/plain", buffer:Buffer.from(source("fair-lock")),
    });
    await expect(page.locator("#pin-status")).toContainText("earlier source");
    await expect(page.locator("#run")).toBeDisabled();
    await page.locator("#run").scrollIntoViewIfNeeded();
    await expect(page.locator("#pin-conflict-message")).toContainText("different model source");
    await expect(page.locator("#pin-conflict-message")).toBeInViewport();
    await expect(page.locator("#run")).toHaveAttribute("aria-describedby","pin-conflict-message");
    const resolvePin=page.getByRole("button",{name:"Clear previous configuration"});
    await resolvePin.focus();
    await page.keyboard.press("Enter");
    await expect(page.locator("#pin-status")).toContainText("No configuration pinned");
    await expect(page.locator("#pin-conflict-message")).toBeEmpty();
    await expect(page.locator("#run")).not.toHaveAttribute("aria-describedby");
    await expect(property).toBeFocused();
    await expect(page.locator("#run")).toBeEnabled();
    await scenario.selectOption("Strong");
    await property.selectOption("MutualExclusion");
    await run(page,"holds");
  });
}

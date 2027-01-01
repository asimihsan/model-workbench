import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckRequest} from "@workbench/check-request";

type VerifiedCheck = Extract<CheckRequest, {operation: "check_verified"}>;
type Generation = NonNullable<NonNullable<VerifiedCheck["options"]>["generation"]>;
// The UI uses "standard" for a request with no verified solver selected.
type SolverOption = NonNullable<VerifiedCheck["solver"]> | "standard";

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  ready(page: Page, route?: string): Promise<void>;
  run(page: Page, outcome: string): Promise<void>;
}

export function registerPolicyCases({test,expect,ready,run}: Hooks) {
  const model = `model Release {
      const approved: Bool
      const notify: Bool
      predicate Impossible = approved and not approved
      scenario S {}
      find instance Impossible in S
    }`;
  test("project unread constants distinguishes representatives from labeled configurations", async ({page}) => {
    await ready(page);
    // Both Boolean constants are free. The contradiction reads only one
    // and forces complete exploration, so the two counts are exact.
    await page.locator("#source-file").setInputFiles({
      name:"release.model", mimeType:"text/plain", buffer:Buffer.from(model),
    });
    await expect(page.locator("#property")).toHaveValue("Impossible");
    await page.locator(".advanced summary").click();
    for (const [mode,coverage,label,count] of [
      ["generic","labeled","Admissible instances","4"],
      ["projected","projected","Admissible representatives","2"],
    ] satisfies [Generation, string, string, string][]) {
      await page.locator("#generation").selectOption(mode);
      await run(page,"instance_not_found");
      await expect(page.locator("#stale-result")).toHaveCount(0);
      await expect(page.getByText("Generation: generic · Coverage: "+coverage,{exact:true})).toBeVisible();
      await expect(page.locator(".stats dt",{hasText:label})).toBeVisible();
      await expect(page.locator("#stat-admissible")).toHaveText(count);
    }
  });

  test("canonical keys require both package name and version", async ({page}) => {
    await ready(page,"/?example=packages");
    await page.locator("#scenario").selectOption("inferred");
    await page.locator("#property").selectOption("VersionClash");
    await page.locator(".advanced summary").click();
    const keys = page.locator("#canonical-keys");
    await keys.fill("name");
    await page.locator("#run").click();
    await expect(page.locator("#engine-error")).toContainText("not certified");
    await expect(page.locator("#engine-error")).toContainText("allDistinct");
    await expect(page.locator("#engine-error")).toContainText("clear the keys");
    await page.locator(".advanced summary").click();
    await page.getByRole("button",{name:"Use name and version"}).click();
    await expect(keys).toHaveValue("name,version");
    await run(page,"instance_found");
    await expect(page.getByText(/Coverage: representatives/)).toBeVisible();
    await expect(page.locator(".stats dt",{hasText:"Admissible representatives"})).toBeVisible();
    await page.getByRole("button",{name:"Clear canonical keys"}).click();
    await expect(page.locator("#property")).toBeFocused();
    await expect(keys).toHaveValue("");
    await page.locator("#scenario").selectOption("inferred");
    await page.locator("#property").selectOption("InstalledDependencies");
    await run(page,"violation");
    await page.getByRole("button",{name:"Verify by replay",exact:true}).click();
    await expect(page.locator(".replay-diagram")).toContainText("Replay verified");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
    await page.locator("#scenario").selectOption("guarded");
    await page.locator("#property").selectOption("InstalledDependencies");
    await run(page,"holds");
    await page.locator("#property").selectOption("CanInstall");
    await run(page,"found");
    await expect(page.getByText(/Coverage: labeled/)).toBeVisible();
    await expect(page.getByRole("button",{name:"Use name and version"})).toHaveCount(0);
  });

  for (const solver of (["auto","standard"] satisfies SolverOption[])) {
    test("canonical keys reject a reversed engine request under "+solver, async ({page}) => {
      await page.context().route("**/pkg/engine-worker.js", async route => {
        const worker = await route.fetch();
        const script = await worker.text();
        const execute = "const response = session.execute(request.request);";
        expect(script).toContain(execute);
        await route.fulfill({response:worker,body:script.replace(execute,`
          const input = JSON.parse(request.request);
          if (input.options?.symmetry) input.options.symmetry.keys.reverse();
          const response = session.execute(JSON.stringify(input));
          if (input.options?.symmetry && JSON.parse(response).report.canonical_keys.join(",") !== "version,name")
            throw Error("Missing reversed control");
        `)});
      });
      await ready(page,"/?example=packages");
      await page.locator("#scenario").selectOption("inferred");
      await page.locator("#property").selectOption("VersionClash");
      await page.locator(".advanced summary").click();
      await page.locator("#solver").selectOption(solver);
      await page.locator("#canonical-keys").fill("name, version");
      await page.locator("#run").click();
      await expect(page.locator("#engine-error")).toContainText("cannot interpret");
      await expect(page.locator("#verdict")).toHaveCount(0);
    });
  }

  const controls: {solver: SolverOption; substitute: Generation}[] =
    (["auto","exhaustive","standard"] satisfies SolverOption[]).map(solver => ({solver,substitute:"projected"}));
  controls.push({solver:"auto",substitute:"auto"});
  for (const {solver,substitute} of controls) {
    const owned = substitute === "auto";
    test("generic check rejects "+(owned ? "owned" : "projected")+" evidence under "+solver, async ({page}) => {
      test.skip(owned && process.env["WORKBENCH_EXPECT_OWNED_SOLVER"] === "0", "Requires the structural solver");
      await page.context().route("**/pkg/engine-worker.js",async route => {
        const worker = await route.fetch();
        const script = await worker.text();
        const execute = "const response = session.execute(request.request);";
        expect(script).toContain(execute);
        await route.fulfill({response:worker,body:script.replace(execute,`
          const input = JSON.parse(request.request);
          let response = session.execute(request.request);
          if (input.options?.generation === "generic") {
            const original = JSON.parse(response).report;
            if ((original.result?.verdict ?? original.outcome) !== "cutoff") throw Error("Expected generic cutoff");
            input.options.generation = ${JSON.stringify(substitute)};
            response = session.execute(JSON.stringify(input));
            const substitute = JSON.parse(response).report;
            if ((substitute.result?.verdict ?? substitute.outcome) !== "instance_not_found") throw Error("Expected complete search");
            if (${owned} && substitute.result.solver.selected !== "owned") throw Error("Expected owned solver");
          }
        `)});
      });
      await ready(page);
      // Enough independent constants to trigger automatic structural SAT.
      const source = owned ? model.replace("const notify: Bool",
        Array.from({length:12},(_,i) => "const notify"+i+": Bool").join(" ")) : model;
      await page.locator("#source-file").setInputFiles({
        name:"release.model", mimeType:"text/plain", buffer:Buffer.from(source),
      });
      await expect(page.locator("#property")).toHaveValue("Impossible");
      await page.locator(".advanced summary").click();
      await page.locator("#solver").selectOption(solver);
      await page.locator("#generation").selectOption("generic");
      await page.locator("#work-limit").fill(owned ? "500" : "20");
      await page.locator("#run").click();
      await expect(page.locator("#engine-error")).toContainText("cannot interpret",{timeout:3000});
      await expect(page.locator("#verdict")).toHaveCount(0);
    });
  }
}

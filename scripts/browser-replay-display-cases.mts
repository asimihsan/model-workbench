import {createHash} from "node:crypto";
import {readFileSync} from "node:fs";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {CheckRequest} from "@workbench/check-request";
import type {ReplayRequest} from "@workbench/replay-request";

type VerifiedCheck = Extract<CheckRequest, {operation: "check_verified"}>;
type Replay = Extract<ReplayRequest, {operation: "replay"}>;

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  ready(page: Page, route: string): Promise<void>;
  run(page: Page, outcome: string): Promise<void>;
}

declare global {
  interface Window {
    largeReplay?: Record<string, unknown>;
    copied?: string;
  }
}

export function registerReplayDisplayCases({test, expect, ready, run}: Hooks) {
  test("a valid trace from another question cannot supply the replay diagram", async ({page}) => {
    await page.route("**/pkg/engine-worker.js", async route => {
      const worker = await route.fetch();
      const script = await worker.text();
      const execute = "const response = session.execute(request.request);";
      const otherProperty: VerifiedCheck["property"] = "Quiescent";
      expect(script).toContain(execute);
      await route.fulfill({response:worker,body:script.replace(execute, `
        let response = session.execute(request.request);
        const input = JSON.parse(request.request);
        if (input.operation === "check_verified" && input.property === "ConvergedWhenQuiescent") {
          const other = JSON.parse(session.execute(JSON.stringify({...input,property:${JSON.stringify(otherProperty)}})));
          const envelope = JSON.parse(response);
          if (!other.report.trace || other.report.trace === envelope.report.trace) throw Error("Missing alternative");
          envelope.report.trace = other.report.trace;
          response = JSON.stringify(envelope);
          // Refresh the transport digest to exercise the independent
          // diagram check even when the bytes agree at both endpoints.
          const bytes = new TextEncoder().encode(response);
          const hash = await crypto.subtle.digest("SHA-256", bytes);
          const digest = Array.from(new Uint8Array(hash), b=>b.toString(16).padStart(2,"0")).join("");
          send({type:"result", id, revision, response, presentation_sha256:digest});
          return;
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
    const jump = page.getByRole("button",{name:"View witness", exact:true});
    await jump.press("Enter");
    const target = page.getByRole("heading",{name:"Witness",exact:true});
    await expect(target).toBeFocused();
    await expect(page.locator("#step-index")).toBeInViewport({ratio:1});
    expect(await target.evaluate(el=>{
      const links = document.querySelector(".investigation-links");
      if (!links) throw Error("Missing investigation links");
      return el.getBoundingClientRect().top >= links.getBoundingClientRect().bottom;
    })).toBe(true);
    await page.locator("#step-index").fill("2");
    await page.locator("#step-index").press("Tab");
    const replay = page.getByRole("button",{name:"Verify by replay"});
    await replay.focus();
    await replay.press("Enter");
    await expect(page.locator(".replay-diagram")).toContainText("Replay verified · 4 steps · 682 work units");
    await jump.click();
    await expect(target).toBeFocused();
    await expect(page.locator("#step-index")).toHaveValue("2");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await expect(page.locator(".replay-diagram iframe")).toHaveCount(0);
    await page.locator("#scenario").selectOption("fifo");
    await expect(replay).toHaveCount(0);
    await expect(page.getByText("Replay verified",{exact:false})).toHaveCount(0);
    await expect(jump).toHaveCount(0);
    await run(page, "holds");
    await expect(jump).toHaveCount(0);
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
    await page.evaluate(() => {
      const post = Worker.prototype.postMessage;
      Worker.prototype.postMessage = function(this: Worker, data: unknown) {
        if (data && typeof data === "object" && "operation" in data && data.operation === "local_replay") {
          window.largeReplay = {...data};
        }
        return Reflect.apply(post,this,arguments);
      };
    });
    await page.locator("#replay-witness").click();
    await expect(page.locator(".replay-diagram")).toContainText("Replay verified · 90 steps",{timeout:5000});
    const external = await page.evaluate(() => new Promise<unknown>((resolve,reject) => {
      const captured = window.largeReplay;
      if (!captured || typeof captured["source"] !== "string" || typeof captured["trace"] !== "string") {
        throw Error("Missing local replay input");
      }
      const request = {...captured,operation:"replay",source:captured["source"],trace:captured["trace"],work_limit:"5000000"} satisfies Replay;
      const worker = new Worker("./tool-worker.js",{type:"module"});
      worker.onmessage = ({data}) => {worker.terminate();resolve(data);};
      worker.onerror = () => {worker.terminate();reject(Error("replay worker failed"));};
      worker.postMessage(request);
    }));
    expect(external).toHaveProperty("status","output_limit");
    expect(external).not.toHaveProperty("report");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","found");
  });

  for (const cancel of [true, false]) {
    test(`replay beside a mobile witness restores keyboard focus on ${cancel ? "cancel" : "completion"}`, async ({page}) => {
      let release!: () => void;
      const held = new Promise<void>(resolve => { release = resolve; });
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
    let release!: () => void;
    const held = new Promise<void>(resolve => { release = resolve; });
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
  ] as const) {
    test(`draw and save a local replay diagram for ${model}`, async ({page,browserName}) => {
      const requests: string[] = [];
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
      expect(await img.evaluate((el: HTMLImageElement)=>el.naturalWidth)).toBeGreaterThan(100);
      expect(await img.evaluate(el=>el.getBoundingClientRect().right <= innerWidth)).toBe(true);
      const frame = page.frameLocator(".replay-diagram iframe");
      await frame.getByRole("button", {name:"Actual size"}).press("Enter");
      expect(await img.evaluate((el: HTMLImageElement)=>el.clientWidth === el.naturalWidth)).toBe(true);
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
      if (browserName === "chromium") {
        await page.context().grantPermissions(["clipboard-read","clipboard-write"],{origin:new URL(page.url()).origin});
      } else {
        await page.evaluate(() => Object.defineProperty(navigator,"clipboard", {configurable:true,value:{
          async writeText(text: string) { window.copied = text; }
        }}));
      }
      const copy = panel.getByRole("button",{name:"Copy as Markdown"});
      await copy.press("Enter");
      await expect(panel).toContainText("Diagram copied as Markdown.");
      const markdown = browserName === "chromium"
        ? await page.evaluate(() => navigator.clipboard.readText())
        : await page.evaluate(() => window.copied);
      if (typeof markdown !== "string") throw Error("Missing copied Markdown");
      expect(markdown).toContain("```mermaid\n"+text+"```");
      expect(markdown).toContain("This does not establish safety.");
      expect(markdown).toContain(`one execution (${steps} steps,`);
      for (const [label,name] of ([["Model","Save source"],["Trace","Save trace"]] as const)) {
        const pending = page.waitForEvent("download");
        await page.getByRole("button",{name,exact:true}).click();
        const bytes = readFileSync(await (await pending).path());
        const digest = createHash("sha256").update(bytes).digest("hex");
        expect(markdown).toContain(label+" SHA-256 `"+digest+"`");
      }
      expect(text).not.toContain("initial<br/>");
      await panel.getByRole("button",{name:"Show initial state and bindings"}).press("Enter");
      await expect(panel).toContainText(`Replayed ${steps} steps`);
      await expect(img).toBeVisible();
      await panel.locator("summary").click();
      const expanded = await panel.locator("pre").innerText();
      expect(expanded).toContain("initial<br/>");
      await page.evaluate(() => Object.defineProperty(navigator,"clipboard", {value:{
        async writeText() { throw Error("Permission denied"); }
      }}));
      await copy.press("Enter");
      await expect(panel).toContainText("Clipboard unavailable");
      const fallback = page.waitForEvent("download");
      await panel.getByRole("button",{name:"Save Markdown"}).press("Enter");
      const file = await fallback;
      expect(file.suggestedFilename()).toBe("execution.md");
      expect(readFileSync(await file.path(),"utf8")).toBe(markdown.replace(text,expanded));
      if (model === "rollback") expect(expanded).toContain("order=Reorderable");
      expect(expanded.includes("loop repeats forever")).toBe(model==="fair-lock");
      expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
      await panel.getByRole("button",{name:"Show changes only"}).click();
      await expect(panel).toContainText(`Replayed ${steps} steps`);
      await panel.locator("summary").click();
      expect(await panel.locator("pre").innerText()).toBe(text);
      await page.locator(".cm-content").click();
      await page.keyboard.insertText(" ");
      await expect(page.locator("#stale-result")).toBeVisible();
      await expect(page.locator("#draw-replay,.replay-diagram")).toHaveCount(0);
    });
  }
}

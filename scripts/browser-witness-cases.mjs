import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";

export function registerWitnessCases({test, expect, ready, run}) {
  test("shorten the Fair Lock loop without replacing the seven-step witness", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/nested/workbench/?example=fair-lock");
    await run(page,"violation");
    await page.locator("#step-index").fill("6");
    await page.locator("#step-index").press("Tab");
    const shorten = page.getByRole("button",{name:"Shorten repeated loop"});
    await shorten.click();
    const panel=page.locator(".replay-diagram");
    await expect(panel).toContainText("Reduced 7 steps to 4");
    await expect(panel).toContainText("A shorter path may exist");
    await expect(page.locator("#step-index")).toHaveValue("6");
    const capture=async (button,filename)=>{
      const download=page.waitForEvent("download");
      await button.click();
      const file=await download;
      if(filename) expect(file.suggestedFilename()).toBe(filename);
      return readFileSync(await file.path(),"utf8");
    };
    const trace=await capture(panel.getByRole("button",{name:"Save shorter trace"}),"shorter.trace.json");
    await page.locator(".advanced summary").click();
    const original=JSON.parse(await capture(page.locator("#save-trace"))).payload;
    const kept=JSON.parse(trace).payload;
    expect(original.witness.steps.length).toBe(7);
    expect(kept).toEqual({...original,witness:{...original.witness,steps:original.witness.steps.slice(0,4)}});
    await page.locator("#trace-file").setInputFiles({name:"shorter.trace.json",mimeType:"application/json",buffer:Buffer.from(trace)});
    await expect(page.locator("#stale-result")).toBeVisible();
    await expect(panel).toHaveCount(0);
    await page.locator("#replay").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","valid_replay");
    await expect(page.locator("#check-evidence")).toBeFocused({timeout:2000});
    await expect(page.locator("#verdict")).toBeInViewport({ratio:1});
    await shorten.click();
    await expect(panel).toContainText("No exact loop repetition found");
    await expect(panel.getByRole("button",{name:"Save shorter trace"})).toHaveCount(0);
  });

  test("loop shortening limits the final tool result without double escaping", async ({page}) => {
    await ready(page,"/nested/workbench/?example=fair-lock");
    const results=await page.evaluate(async()=>{
      const {executeTool}=await import("./webmcp.js");
      const source=await (await fetch("./examples/fair-lock/fair_lock.model")).text();
      const work_limit="5000000";
      const checked=await executeTool("check_verified",{source,scenario:"Weak",property:"NoStarvation",solver:"auto",work_limit});
      const encoder=new TextEncoder();
      const measure=async copies=>{
        const trace=JSON.parse(checked.report.trace);
        const steps=trace.payload.witness.steps;
        const period=steps.slice(1,4);
        steps.splice(1,0,...Array(copies).fill(period).flat());
        trace.payload.lasso.loop_start+=copies*period.length;
        const hash=await crypto.subtle.digest("SHA-256",encoder.encode(JSON.stringify(trace.payload)));
        trace.sha256=Array.from(new Uint8Array(hash),b=>b.toString(16).padStart(2,"0")).join("");
        const result=await executeTool("shorten_loop",{source,trace:JSON.stringify(trace),work_limit});
        return {status:result.status,bytes:encoder.encode(JSON.stringify(result)).length,
          steps:result.report?.outcome?.retained_steps};
      };
      return [await measure(30),await measure(41),await measure(42)];
    });
    expect(results[0]).toMatchObject({status:"shortened",steps:94});
    expect(results[0].bytes).toBeLessThanOrEqual(65536);
    expect(results[1]).toMatchObject({status:"shortened",steps:127});
    expect(results[1].bytes).toBeGreaterThan(65000);
    expect(results[1].bytes).toBeLessThanOrEqual(65536);
    expect(results[2].status).toBe("output_limit");
  });

  for (const diagram of [false, true]) {
    const artifact = diagram ? "diagram" : "shorter trace";
    test(`a substituted ${artifact} cannot be downloaded or returned by the tool`, async ({page}) => {
      await page.route("**/tool-worker.js",async route=>{
        const worker=await route.fetch();
        await route.fulfill({response:worker,body:(await worker.text())+`
          const sendPacket=self.postMessage.bind(self);
          let original;
          self.addEventListener("message",e=>{ original=e.data.trace; });
          self.postMessage=packet=>{
            const response=packet.raw ? JSON.parse(packet.raw) : packet;
            if(response.report?.kind==="replay_diagram_v1"){
              response.report.mermaid=response.report.mermaid.replace("replayed ", "replayed WrongClaim ");
              if(packet.raw) packet.raw=JSON.stringify(response);
            }
            if(response.report?.outcome?.status==="shortened"){
              response.report.outcome.trace=original;
              if(packet.raw) packet.raw=JSON.stringify(response);
            }
            sendPacket(packet);
          };
        `});
      });
      await ready(page,"/nested/workbench/?example=fair-lock");
      await run(page,"violation");
      await page.locator(diagram ? "#draw-replay" : "#shorten-loop").click();
      await expect.soft(page.locator(".replay-diagram")).toContainText(
        diagram ? "Diagram unavailable" : "Loop shortening unavailable",{timeout:5000});
      await expect.soft(page.locator(".replay-diagram iframe, .replay-diagram pre")).toHaveCount(0,{timeout:500});
      await expect.soft(page.getByRole("button",{name:diagram ? "Save Mermaid" : "Save shorter trace"})).toHaveCount(0,{timeout:500});
      const result=await page.evaluate(async operation=>{
        const {executeTool}=await import("./webmcp.js");
        const source=await (await fetch("./examples/fair-lock/fair_lock.model")).text();
        const work_limit="5000000";
        const checked=await executeTool("check_verified",{source,scenario:"Weak",property:"NoStarvation",solver:"auto",work_limit});
        return executeTool(operation,{source,trace:checked.report.trace,work_limit});
      },diagram ? "replay_diagram" : "shorten_loop");
      expect(result).toEqual({status:"execution_error"});
    });
  }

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
    const jump = page.getByRole("button",{name:"View witness", exact:true});
    await jump.press("Enter");
    const target = page.getByRole("heading",{name:"Witness",exact:true});
    await expect(target).toBeFocused();
    await expect(page.locator("#step-index")).toBeInViewport({ratio:1});
    expect(await target.evaluate(el=>el.getBoundingClientRect().top >=
      document.querySelector(".investigation-links").getBoundingClientRect().bottom)).toBe(true);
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
      Worker.prototype.postMessage = function(data,...args) {
        if (data.operation === "local_replay") window.largeReplay = data;
        return post.call(this,data,...args);
      };
    });
    await page.locator("#replay-witness").click();
    await expect(page.locator(".replay-diagram")).toContainText("Replay verified · 90 steps",{timeout:5000});
    const external = await page.evaluate(() => new Promise((resolve,reject) => {
      const worker = new Worker("./tool-worker.js",{type:"module"});
      worker.onmessage = ({data}) => {worker.terminate();resolve(data);};
      worker.onerror = () => {worker.terminate();reject(Error("replay worker failed"));};
      worker.postMessage({...window.largeReplay,operation:"replay",work_limit:"5000000"});
    }));
    expect(external.status).toBe("output_limit");
    expect(external).not.toHaveProperty("report");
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
    test(`draw and save a local replay diagram for ${model}`, async ({page,browserName}) => {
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
      if (browserName === "chromium") {
        await page.context().grantPermissions(["clipboard-read","clipboard-write"],{origin:new URL(page.url()).origin});
      } else {
        await page.evaluate(() => Object.defineProperty(navigator,"clipboard", {configurable:true,value:{
          async writeText(text) { window.copied = text; }
        }}));
      }
      const copy = panel.getByRole("button",{name:"Copy as Markdown"});
      await copy.press("Enter");
      await expect(panel).toContainText("Diagram copied as Markdown.");
      const markdown = browserName === "chromium"
        ? await page.evaluate(() => navigator.clipboard.readText())
        : await page.evaluate(() => window.copied);
      expect(markdown).toContain("```mermaid\n"+text+"```");
      expect(markdown).toContain("This does not establish safety.");
      expect(markdown).toContain(`one execution (${steps} steps,`);
      for (const [label,name] of [["Model","Save source"],["Trace","Save trace"]]) {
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

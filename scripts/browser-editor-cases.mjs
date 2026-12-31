// Exercise editor navigation, source identity and isolated policy changes.
import { readFileSync } from "node:fs";

export function registerEditorCases({test, expect, ready, openSource, source}) {
  test("binding preview exposes the policy behind a Fencing result", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/?example=fencing");
    await page.locator("#scenario").selectOption("VolatileFence");
    await page.locator("#property").selectOption("NoStaleWrites");
    const settings=page.locator("#scenario-settings");
    const check = async outcome=>{
      await page.locator("#run").click();
      await expect(page.locator("#stale-result")).toHaveCount(0);
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome",outcome);
      await expect(page.locator("#scenario")).toHaveValue("VolatileFence");
    };
    const heading = page.locator(".query-kind");
    const snapshot = page.locator("#checked-settings");
    await check("violation");
    await expect(heading).toHaveText("NoStaleWrites in VolatileFence");
    await expect(snapshot).toContainText("policy = VolatileFence");
    await page.locator("#scenario").selectOption("Safe");
    await expect(page.locator("#stale-result")).toBeVisible();
    await expect(heading).toHaveText("NoStaleWrites in VolatileFence");
    await expect(snapshot).toContainText("policy = VolatileFence");
    await page.locator("#scenario").selectOption("VolatileFence");
    await settings.getByRole("button",{name:"policy = VolatileFence"}).click();
    await expect(page.locator(".cm-content")).toBeFocused();
    await page.locator("#binding-choice").selectOption("Fenced");
    await page.getByRole("button",{name:"Replace VolatileFence with Fenced"}).click();
    await expect(settings).toContainText("policy = Fenced");
    await expect(snapshot).toContainText("policy = VolatileFence");
    await check("holds");
    await expect(snapshot).toContainText("policy = Fenced");
    await page.locator(".cm-content").focus();
    await page.keyboard.press("Control+z");
    await expect(settings).toContainText("policy = VolatileFence");
    await expect(snapshot).toContainText("policy = Fenced");
    await check("violation");
    await expect(snapshot).toContainText("policy = VolatileFence");
    expect(await settings.evaluate(el=>el.scrollWidth<=el.clientWidth)).toBe(true);
  });

  test("binding preview never substitutes an invisible choice after cursor movement", async ({page}) => {
    await ready(page);
    const text = "model Choice { enum Policy { A, B, C } const mode: Policy\nscenario Base { bind mode = A }\npredicate Ready = mode == A\nfind instance Ready in Base\n}";
    await openSource(page,text);
    await expect(page.locator("#scenario")).toHaveValue("Base");
    const editor=page.locator(".cm-content");
    await page.locator(".cm-line").filter({hasText:"bind mode"}).click({position:{x:175,y:8}});
    const choice=page.locator("#binding-choice");
    const apply=page.locator("#apply-binding");
    await choice.selectOption("C");
    await expect(apply).toHaveText("Replace A with C");
    await editor.focus();
    await page.keyboard.press("ArrowRight");
    const displayed=await choice.inputValue();
    expect(["B","C"]).toContain(displayed);
    expect(await apply.innerText()).toBe("Replace A with "+displayed);
    await apply.click();
    await expect(editor).toContainText("bind mode = "+displayed);
  });

  test("comparison choices survive a policy edit and Undo but evidence needs a fresh run", async ({page}) => {
    await ready(page,"/?example=rollback");
    await page.locator("#scenario").selectOption("reorderable");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    await page.locator("#compare-heading").click();
    await page.locator("#contrast-alternative").selectOption("fifo");
    const choices = page.locator("#compare-variables");
    for (const name of ["running","intent"]) {
      await choices.getByRole("button",{name,exact:true}).click();
    }
    const compare = async () => {
      await page.locator("#run-contrast").click();
      await expect(page.locator("#contrast-blocked")).toContainText("Call 3 · deliver(RollbackCommand)");
      const rows = page.locator("#compared-variables li");
      await expect(rows.first()).toContainText("running");
      await expect(rows.last()).toContainText("intent");
    };
    const selected = choices.locator('[aria-pressed=true]');
    const setting = value => page.locator("#scenario-settings").getByRole("button",{name:"order = "+value});
    await compare();
    await setting("Reorderable").click();
    await page.locator("#apply-binding").click();
    await expect(setting("Fifo")).toBeVisible();
    await expect(page.locator("#stale-result")).toBeVisible();
    await expect(selected).toHaveCount(2, {timeout:2000});
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","holds");
    const editor = page.locator(".cm-content");
    await editor.focus();
    await page.keyboard.press("Control+z");
    await expect(setting("Reorderable")).toBeVisible();
    await expect(page.locator("#stale-result")).toBeVisible();
    await expect(selected).toHaveCount(2);
    await compare();
    await editor.focus();
    await page.keyboard.press("Control+Shift+z");
    await expect(setting("Fifo")).toBeVisible();
    await expect(selected).toHaveCount(2);
    await page.keyboard.press("Control+End");
    await page.keyboard.type(" ");
    await expect(page.locator("#stale-result")).toBeVisible();
    await expect(choices).toBeVisible();
    await expect(selected).toHaveCount(0);
  });

  test("a previous exhaustive check cannot borrow a newer policy label", async ({page}) => {
    await page.addInitScript(() => {
      // Edits terminate the original Worker. Keep its packet in the page,
      // then preserve the replacement Worker's current request ID and revision.
      let previous;
      window.Worker = class extends Worker {
        set onmessage(handler) {
          super.onmessage = handler && (event => {
            const message = JSON.parse(event.data);
            if (message.type === "result" && JSON.parse(message.response).report?.kind === "check") {
              if (previous) {
                window.substituted = [previous, message.response].map(text => {
                  const {selection, outcome} = JSON.parse(text).report;
                  return [selection.bindings.find(b => b.name === "policy").value.value.name, outcome];
                });
                message.response = previous;
                return handler(new MessageEvent("message", {data: JSON.stringify(message)}));
              }
              previous = message.response;
            }
            handler(event);
          });
        }
      };
    });
    await ready(page,"/?example=fencing");
    await page.locator("#scenario").selectOption("VolatileFence");
    await page.locator("#property").selectOption("NoStaleWrites");
    await page.locator(".advanced summary").click();
    await page.locator("#solver").selectOption("standard");
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await expect(page.locator("#checked-settings")).toContainText("policy = VolatileFence");
    await page.locator("#scenario-settings").getByRole("button",{name:"policy = VolatileFence"}).click();
    await page.locator("#binding-choice").selectOption("Fenced");
    await page.locator("#apply-binding").click();
    await expect(page.locator("#scenario-settings")).toContainText("policy = Fenced");
    await page.locator("#run").click();
    await expect(page.locator("#run")).toBeEnabled();
    expect(await page.evaluate(() => window.substituted)).toEqual([
      ["VolatileFence", "violation"], ["Fenced", "holds"],
    ]);
    await expect(page.locator("#verdict")).toHaveCount(0,{timeout:2000});
    await expect(page.locator("#checked-settings")).toHaveCount(0);
    await expect(page.locator("#engine-error")).toContainText("cannot interpret");
  });

  async function countMessages(page) {
    await page.addInitScript(() => {
      window.sent = [];
      const post = Worker.prototype.postMessage;
      Worker.prototype.postMessage = function (...args) {
        window.sent.push(JSON.stringify(args[0]));
        return post.apply(this,args);
      };
    });
  }

  test("trace links survive cancelling the initial comparison", async ({page}) => {
    await page.addInitScript(() => {
      const send = Worker.prototype.postMessage;
      Worker.prototype.postMessage = function(packet,...rest) {
        const envelope = typeof packet === "string" ? JSON.parse(packet) : {};
        if (typeof envelope.request === "string" && JSON.parse(envelope.request).operation === "contrast") return;
        return send.call(this,packet,...rest);
      };
    });
    await ready(page,"/?example=fencing");
    await page.locator("#scenario").selectOption("VolatileFence");
    await page.locator("#property").selectOption("NoStaleWrites");
    await page.locator("#run").click();
    await page.locator("#step-index").fill("5");
    await page.locator("#step-index").press("Tab");
    await page.locator("#compare-heading").click();
    await page.locator("#contrast-alternative").selectOption("Safe");
    await page.locator("#run-contrast").click();
    const back = page.locator("#return-witness");
    await expect(back).toBeDisabled();
    await page.locator("#cancel").click();
    await expect(page.locator("#transport-status")).toContainText("Cancelled");
    await expect(back).toBeEnabled({timeout:3000});
    await back.click();
    await expect(page.locator("#selected-step")).toHaveText("5. restart()");
    await expect(page.locator("#contrast-result")).toHaveCount(0);
  });

  test("short source keeps the guard and its return button together", async ({page}) => {
    await page.setViewportSize({width:360,height:640});
    await ready(page);
    await openSource(page,`model M {
      var x: Bool
      init { not x }
      action go() when not x { x := true }
      invariant Safe = not x
      scenario S {}
      check Safe in S
    }`);
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await page.locator("#step-index").fill("1");
    await page.locator("#step-index").press("Tab");
    await page.getByRole("button",{name:"Show guard for go",exact:true}).click();
    await page.evaluate(()=>new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done()))));
    await expect(page.getByRole("button",{name:"Back to step 1",exact:true})).toBeInViewport({ratio:1,timeout:2000});
    expect(await page.evaluate(()=>window.getSelection().getRangeAt(0).getBoundingClientRect().top >=
      document.querySelector(".investigation-links").getBoundingClientRect().bottom)).toBe(true);
  });

  test("trace links return from Compare to the original witness after side replay", async ({page}) => {
    await countMessages(page);
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/?example=fencing");
    await page.locator("#scenario").selectOption("VolatileFence");
    await page.locator("#property").selectOption("NoStaleWrites");
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    const original = await page.locator("#stat-work").textContent();
    await page.locator("#compare-heading").click();
    await page.locator("#contrast-alternative").selectOption("Safe");
    await page.locator("#compare-variables").getByRole("button",{name:"stored",exact:true}).click();
    await page.locator("#step-index").fill("5");
    await page.locator("#step-index").press("Tab");
    const step = page.locator("#selected-step");
    await expect(step).toHaveText("5. restart()");
    const full = page.locator(".witness details").filter({hasText:"Full state"}).first();
    await full.locator("summary").first().click();
    await expect(full.locator("dl")).toBeVisible();
    await page.locator("#run-contrast").click();
    await page.locator("#contrast-replay-baseline").click();
    await expect(page.locator("#contrast-replay-result")).toContainText("original trace replayed");
    const back = page.locator("#return-witness");
    await expect(back).toContainText("step 5",{timeout:3000});
    const sends = await page.evaluate(()=>window.sent.length);
    await back.click();
    await expect(step).toBeFocused();
    await expect(step).toHaveText("5. restart()");
    await expect(full.locator("dl")).toBeVisible({timeout:2000});
    await expect(full).toContainText("acknowledged");
    await expect(page.locator("#stat-work")).toHaveText(original);
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await expect(page.locator("#trace-links")).toContainText("Show assignment to stored");
    expect(await page.evaluate(()=>window.sent.length)).toBe(sends);
    await page.locator("#step-index").fill("6");
    await page.locator("#step-index").press("Tab");
    await expect(step).toHaveText("6. deliver(c=Alice)");
    await expect(full.locator("dl")).toBeHidden();
    await page.locator("#run-contrast").click();
    await expect(back).toBeEnabled();
    await page.locator(".advanced summary").click();
    await page.locator("#work-limit").fill("1");
    await expect(back).toHaveCount(0);
    await page.locator("#work-limit").fill("5000000");
    await expect(back).toHaveCount(0);
    await page.locator("#run").click();
    await expect(step).toHaveText("Initial state");
    await expect(full.locator("dl")).toBeVisible();
    await full.evaluate(panel=>new Promise(resolve=>{
      panel.addEventListener("toggle",()=>resolve(),{once:true});
      panel.querySelector("summary").click();
    }));
    await expect(full.locator("dl")).toBeHidden();
    await page.locator("#run").click();
    await expect(step).toHaveText("Initial state");
    await expect(full.locator("dl")).toBeVisible();
    await page.locator("#step-index").fill("5");
    await page.locator("#step-index").press("Tab");
    await expect(step).toHaveText("5. restart()");
    await expect(full.locator("dl")).toBeHidden();
  });

  test("trace links return to the exact Fencing assignment without a new search", async ({page}) => {
    await countMessages(page);
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/?example=fencing");
    await page.locator("#scenario").selectOption("VolatileFence");
    await page.locator("#property").selectOption("NoStaleWrites");
    await page.locator("#run").click();
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    const links = page.locator("#trace-links");
    await expect(links).toHaveCount(0);
    const heading = page.locator("#selected-step");
    const state = page.locator("#step-index");
    const original = await page.locator("#stat-work").textContent();
    const sends = await page.evaluate(()=>window.sent.length);
    for (const [index, action, variable] of [[5,"restart()", "stored"],[6,"deliver(c=Alice)", "stale"]]) {
      if (index === 6) {
        await page.setViewportSize({width:360,height:640});
        await page.locator(".cm-scroller").evaluate(el=>{el.scrollTop = el.scrollHeight;});
      }
      await state.fill(String(index));
      await state.press("Tab");
      await expect(heading).toHaveText(index+". "+action);
      const changes = page.locator("#witness-changes");
      const row = changes.locator("dt").filter({hasText:new RegExp("^"+variable+"$")});
      await expect(row.locator("+ dd")).toHaveText(index===5 ? "Two → Zero" : "false → true");
      await expect(changes).not.toContainText("acknowledged");
      expect(await links.evaluate(el=>el.scrollWidth<=el.clientWidth)).toBe(true);
      await links.getByRole("button",{name:"Show assignment to "+variable, exact:true}).click();
      await expect(page.locator(".cm-content")).toBeFocused();
      const write = variable === "stored"
        ? "stored := if policy == VolatileFence then Zero else stored"
        : "stale := stale or (accepts(c) and older(token(c), acknowledged))";
      await expect.poll(()=>page.evaluate(()=>window.getSelection().toString())).toBe(write);
      await expect(page.locator("#source-actions")).toContainText("Back to step "+index);
      // Keyboard focus alone can leave both the selection and return action offscreen.
      await expect.poll(()=>page.evaluate(()=>{
        const range = window.getSelection().getRangeAt(0).getBoundingClientRect();
        const back = document.querySelector("#source-actions button").getBoundingClientRect();
        const editor = document.querySelector(".cm-scroller").getBoundingClientRect();
        const nav = document.querySelector(".investigation-links").getBoundingClientRect();
        return range.top >= Math.max(nav.bottom, editor.top, 0) && range.bottom <= Math.min(innerHeight, editor.bottom)
          && back.top >= Math.max(nav.bottom, 0) && back.bottom <= innerHeight;
      }),{timeout:3000}).toBe(true);
      await page.keyboard.press("Alt+Enter");
      await expect(heading).toBeFocused();
      await expect(heading).toHaveText(index+". "+action);
      await expect(page.locator("#stat-work")).toHaveText(original);
    }
    await links.getByRole("button",{name:"Show guard for deliver"}).click();
    expect(await page.evaluate(()=>window.sent.length)).toBe(sends);
    await page.keyboard.insertText("true");
    await expect(page.locator(".cm-content")).toContainText("action deliver(c: Client) when true {");
    await expect(page.locator("#stale-result")).toBeVisible();
    await expect(links).toHaveCount(0);
    await expect(page.locator("#source-actions button")).toHaveCount(0);
  });

  test("trace links distinguish two Rollback deliveries in one witness", async ({page}) => {
    await ready(page);
    await openSource(page, ("// 📬 action deliver\n"+source("rollback")).replaceAll("\n","\r\n"));
    await page.locator("#scenario").selectOption("reorderable");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    await page.locator("#run").click();
    const state = page.locator("#step-index");
    await state.fill("4");
    await state.press("Tab");
    const heading = page.locator("#selected-step");
    const show = page.getByRole("button",{name:"Show action deliver",exact:true});
    const actions = page.locator("#source-actions");
    await expect(heading).toHaveText("4. deliver(id=Upgrade)");
    await show.click();
    await expect(actions).toContainText("Back to step 4");
    await actions.getByRole("button",{name:"Previous call at step 3"}).click();
    await expect(heading).toBeFocused();
    await expect(heading).toHaveText("3. deliver(id=RollbackCommand)");
    await show.click();
    await actions.getByRole("button",{name:"Next call at step 4"}).click();
    await expect(heading).toHaveText("4. deliver(id=Upgrade)");
    await expect(page.locator("#stale-result")).toHaveCount(0);
  });

  test("trace links bound large write sets and omit unchanged assignments", async ({page}) => {
    const fields=Array.from({length:16},(_,i)=>"b"+i);
    await ready(page);
    await openSource(page, [
      "model Switches {", ...fields.map(f=>"var "+f+": Bool"),
      "init { "+fields.map(f=>"not "+f).join(" and ")+" }",
      "action start() when not b1 { b0 := b0", ...fields.slice(1).map(f=>f+" := true"),"}",
      "invariant Safe = not b1", "scenario S {}", "check Safe in S", "}",
    ].join("\n"));
    await page.locator("#run").click();
    await page.locator("#step-index").fill("1");
    await page.locator("#step-index").press("Tab");
    const links=page.locator("#trace-links");
    await expect(links.locator("button")).toHaveCount(10);
    await expect(links).toContainText("additional assignments");
    await expect(links).not.toContainText("assignment to b0");
  });

  test("binding preview changes only the chosen assumption and undo restores the failure", async ({page}) => {
    await page.setViewportSize({width:390,height:844});
    await ready(page);
    const original = ("// 🚎 é\n"+source("rollback")).replaceAll("\n","\r\n");
    const replacement = original.replace("bind order = Reorderable","bind order = Fifo");
    await openSource(page,original);
    await page.locator("#scenario").selectOption("reorderable");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    const check = async outcome => {
      await page.locator("#run").click();
      await expect(page.locator("#stale-result")).toHaveCount(0);
      await expect(page.locator("#verdict")).toHaveAttribute("data-outcome",outcome);
    };
    const saved = async () => {
      const file = page.waitForEvent("download");
      await page.getByRole("button",{name:"Save source",exact:true}).click();
      return readFileSync(await (await file).path(),"utf8");
    };
    await check("violation");
    const editor = page.locator(".cm-content");
    await editor.focus();
    await page.keyboard.press("ControlOrMeta+Alt+g");
    const line = original.split("\n").findIndex(text=>text.includes("bind order = Reorderable"))+1;
    await page.locator(".cm-goto-line input").fill(`${line}:10`);
    await page.keyboard.press("Enter");
    await expect(page.locator("#binding-preview")).toContainText("reorderable · order = Reorderable");
    await page.keyboard.press("Alt+Enter");
    await expect(page.locator("#binding-choice")).toBeFocused();
    await expect(page.locator("#apply-binding")).toHaveText("Replace Reorderable with Fifo");
    await expect(page.locator("#stale-result")).toHaveCount(0);
    await page.locator("#apply-binding").click();
    await expect(page.locator("#stale-result")).toBeVisible();
    expect(await saved()).toBe(replacement);
    await check("holds");
    await editor.focus();
    await page.keyboard.press("Control+z");
    await expect(page.locator("#stale-result")).toBeVisible();
    expect(await saved()).toBe(original);
    await check("violation");
    await editor.focus();
    await page.keyboard.press("Control+Shift+z");
    expect(await saved()).toBe(replacement);
    await expect(page.locator("#stale-result")).toBeVisible();
  });

  test("binding preview names inherited effects and isolates adjacent typing", async ({page}) => {
    await ready(page);
    const text = "model Toggle { const enabled: Bool\nscenario Base { bind enabled = true }\nscenario Child extends Base {}\npredicate Ready = enabled\nfind instance Ready in Child\n}";
    await openSource(page,text);
    await expect(page.locator("#scenario")).toHaveValue("Child");
    const editor=page.locator(".cm-content");
    await page.locator("#scenario-settings").getByRole("button",{name:"enabled = true (from Base)"}).click();
    const preview = page.locator("#binding-preview");
    await expect(preview).toContainText("Also changes Child.");
    await expect(preview).toContainText("This edits Base.");
    await page.locator("#apply-binding").click();
    await expect(editor).toContainText("bind enabled = false");
    await page.keyboard.press("ArrowRight");
    await page.keyboard.type(" ");
    await page.keyboard.press("Control+z");
    await expect(editor).toContainText("bind enabled = false");
    await page.keyboard.press("Control+z");
    await expect(editor).toContainText("bind enabled = true");
    await openSource(page,text.replace("\n","\r\n"));
    await page.locator(".cm-line").filter({hasText:"bind enabled"}).click({position:{x:175,y:8}});
    await expect(page.locator("#source-actions")).toContainText("uniform CRLF");
    await expect(page.locator("#apply-binding")).toHaveCount(0);
  });

  test("source actions at the end of a declaration line preserve the exact question",async ({page})=>{
    await page.setViewportSize({width:1280,height:900});
    await countMessages(page);
    await ready(page,"/?example=rollback");
    const hint=page.locator(".source-hint");
    await expect(hint).toBeVisible();
    await expect(page.locator(".source-hint + #source-editor")).toBeVisible();
    const shortcuts="Alt + Enter uses the source action at the cursor. ⌘/Ctrl + Enter runs the toolbar check.";
    await expect(hint).toHaveText(shortcuts);
    await expect(page.locator(".cm-content")).toHaveAccessibleDescription(shortcuts,{timeout:3000});
    const before=await page.evaluate(()=>window.sent.length);
    const action=page.locator("#source-actions button");
    const variable=page.locator(".cm-line").filter({hasText:"var running:"});
    await variable.click({position:{x:380,y:7}});
    await expect(action).toHaveText("Add running to Compare",{timeout:3000});
    await page.keyboard.press("Control+End");
    await page.keyboard.press("ArrowUp");
    await page.keyboard.press("ArrowUp");
    await page.keyboard.press("End");
    await expect(action).toHaveText("Run ConvergedWhenQuiescent in reorderable");
    await page.keyboard.press("ArrowUp");
    await page.keyboard.press("End");
    await expect(action).toHaveText("Run ConvergedWhenQuiescent in fifo");
    await page.keyboard.press("Shift+ArrowRight");
    await expect(action).toHaveCount(0);
    expect(await page.evaluate(()=>window.sent.length)).toBe(before);
    await page.setViewportSize({width:390,height:844});
    await page.keyboard.press("ArrowLeft");
    await expect(action).toHaveText("Run ConvergedWhenQuiescent in fifo");
    await page.keyboard.press("Alt+Enter");
    await expect(page.locator("#scenario")).toHaveValue("fifo");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","holds");
    await expect(page.locator("#check-evidence")).toBeFocused({timeout:3000});
    await expect(page.locator("#verdict")).toBeInViewport({ratio:1,timeout:3000});
  });

  test("source actions run the exact Rollback query without searching on cursor movement", async ({page}) => {
    await countMessages(page);
    await ready(page);
    await openSource(page,("// 📬 é\n"+source("rollback")).replaceAll("\n","\r\n"));
    await expect(page.locator("#scenario")).toHaveValue("fifo");
    const before = await page.evaluate(()=>window.sent.length);
    const editor = page.locator(".cm-content");
    const action = page.locator("#source-actions button");
    await editor.focus();
    await page.keyboard.press("Control+End");
    await page.keyboard.press("ArrowUp");
    await page.keyboard.press("ArrowUp");
    await page.keyboard.press("Home");
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("ArrowRight");
    await expect(action).toHaveText("Run ConvergedWhenQuiescent in reorderable");
    await page.keyboard.press("ArrowUp");
    await expect(action).toHaveText("Run ConvergedWhenQuiescent in fifo");
    await page.keyboard.press("ArrowUp");
    await expect(action).toHaveCount(0);
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Shift+ArrowDown");
    await expect(action).toHaveCount(0);
    await page.keyboard.press("ArrowRight");
    await expect(action).toHaveText("Run ConvergedWhenQuiescent in reorderable");
    expect(await page.evaluate(()=>window.sent.length)).toBe(before);
    await page.keyboard.press("Tab");
    await expect(action).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page.locator("#scenario")).toHaveValue("reorderable");
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await editor.focus();
    await page.keyboard.press("Home");
    await page.keyboard.press("End");
    await page.keyboard.press("Control+ArrowLeft");
    await page.keyboard.type(" ");
    await expect(action).toHaveCount(0);
    await expect(action).toHaveText("Run ConvergedWhenQuiescent in reorderable");
    await expect(page.locator("#stale-result")).toBeVisible();
    await page.keyboard.press("Alt+Enter");
    await expect(page.locator("#stale-result")).toHaveCount(0);
    await expect(page.locator("#verdict")).toHaveAttribute("data-outcome","violation");
    await editor.focus();
    await page.keyboard.type("!");
    await expect(action).toHaveCount(0);
    await expect(page.locator("#stale-result")).toBeVisible();
  });

  test("source actions connect a variable to Compare and invariant to coverage", async ({page}) => {
    await countMessages(page);
    await page.setViewportSize({width:390,height:844});
    await ready(page,"/?example=rollback");
    await page.locator("#scenario").selectOption("reorderable");
    await page.locator("#property").selectOption("ConvergedWhenQuiescent");
    const actions = page.locator("#source-actions");
    await page.locator(".cm-line").filter({hasText:"var running:"}).click({position:{x:36,y:8}});
    await actions.getByRole("button",{name:"Add running to Compare"}).click();
    await expect(page.locator("#contrast-alternative")).toBeFocused();
    await page.locator("#contrast-alternative").selectOption("fifo");
    await page.locator("#run-contrast").click();
    const result = page.locator("#compared-variables");
    await expect(result).toContainText("running Equal at every compared state.");
    await result.getByRole("button",{name:"Show declaration of running"}).click();
    await expect(page.locator(".cm-content")).toBeFocused();
    await expect(actions.getByRole("button",{name:"Back to comparison"})).toBeVisible();
    await page.keyboard.press("Alt+Enter");
    await expect(result).toBeFocused();
    // CodeMirror only renders a window of the document on narrow screens.
    const line = source("rollback").split("\n").findIndex(text=>text.includes("invariant ConvergedWhenQuiescent"))+1;
    await page.locator(".cm-content").focus();
    await page.keyboard.press("ControlOrMeta+Alt+g");
    await page.locator(".cm-goto-line input").fill(`${line}:4`);
    await page.keyboard.press("Enter");
    await page.locator(".cm-line").filter({hasText:"invariant ConvergedWhenQuiescent"}).click({position:{x:36,y:8}});
    await actions.getByRole("button",{name:"Check coverage of ConvergedWhenQuiescent in reorderable"}).click();
    await expect(page.locator("#branch-coverage-heading")).toBeFocused();
    await expect(page.locator("#live-coverage")).toBeVisible();
    await expect(page.locator("#transport-status")).toContainText("Coverage stopped at a violation.");
    await expect(page.locator("#run-coverage")).toBeEnabled();
    const before = await page.evaluate(()=>window.sent.length);
    const observation = page.locator("#live-coverage li").filter({hasText:"Show condition in source"}).first();
    await observation.getByRole("button",{name:"Show condition in source"}).click();
    await actions.getByRole("button",{name:"Back to coverage"}).click();
    await expect(observation).toBeFocused();
    expect(await page.evaluate(()=>window.sent.length)).toBe(before);
    expect(await actions.evaluate(el=>el.scrollWidth<=el.clientWidth)).toBe(true);
  });
}

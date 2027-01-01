import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {ContrastRequest} from "@workbench/contrast-request";
import type {OrdinaryCheckReply} from "@workbench/ordinary-check-reply";

type OrdinaryReport = Extract<OrdinaryCheckReply, {ok: true}>["report"];
type PolicyOutcome = [policy: string, outcome: OrdinaryReport["outcome"]];

interface Hooks {
  test: typeof playwright.test;
  expect: typeof playwright.expect;
  ready(page: Page, route?: string): Promise<void>;
}

declare global {
  interface Window {
    substituted: PolicyOutcome[];
  }
}

const contrastOperation = "contrast" satisfies ContrastRequest["operation"];

export function registerEditorTransport({test, expect, ready}: Hooks) {
  // Keep the substituted Worker packets independent of the production parser.
  test("a previous exhaustive check cannot borrow a newer policy label", async ({page}) => {
    await page.addInitScript(`(() => {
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
    })();`);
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
    const expected = [
      ["VolatileFence", "violation"], ["Fenced", "holds"],
    ] satisfies PolicyOutcome[];
    expect(await page.evaluate(() => window.substituted)).toEqual(expected);
    await expect(page.locator("#verdict")).toHaveCount(0,{timeout:2000});
    await expect(page.locator("#checked-settings")).toHaveCount(0);
    await expect(page.locator("#engine-error")).toContainText("cannot interpret");
  });

  test("trace links survive cancelling the initial comparison", async ({page}) => {
    await page.addInitScript(`(() => {
      const send = Worker.prototype.postMessage;
      Worker.prototype.postMessage = function(packet,...rest) {
        const envelope = typeof packet === "string" ? JSON.parse(packet) : {};
        if (typeof envelope.request === "string" && JSON.parse(envelope.request).operation === "${contrastOperation}") return;
        return send.call(this,packet,...rest);
      };
    })();`);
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
}

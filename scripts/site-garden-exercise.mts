import {getSiteAsset} from "./site-asset.mts";
import {refreshLessonSummaries} from "./site-lesson-receipts.mts";
import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import type playwright from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {Page} from "../crates/web/bridge/node_modules/@playwright/test/index.js";
import type {PendingCoverageReply} from "@workbench/pending-coverage-reply";

type StormPolicy = "off" | "late" | "any";
type Mutation = "counts" | "binding" | "zero" | "budget" | "undercharge";
type PendingReport = Extract<PendingCoverageReply, {ok: true}>["report"];

declare global {
  interface Window {
    alter?: Mutation;
    changed?: number;
    denyCopy?: (reason: unknown) => void;
  }
}

// Independent transition relation for this one-bed example. Each event
// can occur at most once. Record the source state of every possible storm.
function storms(policy: StormPolicy): [number, number, number] {
  const pending: boolean[] = [];
  const reachable = new Set([0]);
  const tools = 1, hail = 2, water = 4;
  for (const state of reachable) {
    reachable.add(state | tools);
    if ((state & tools) && !(state & hail)) reachable.add(state | water);
    if (policy === "off" || (state & hail) || (policy === "late" && !(state & water))) continue;
    reachable.add(state | hail);
    pending.push(!(state & water));
  }
  return [reachable.size,pending.length,pending.filter(Boolean).length];
}

export async function investigateGarden(page: Page,expect: typeof playwright.expect,origin: string,mount: string) {
  await page.goto(origin+mount+"docs/garden-tutorial/");
  const lab = page.locator("#garden-lab");
  const run = lab.locator("#garden-run");
  const status = lab.getByRole("status");
  const detail = lab.locator("#garden-detail");
  const preview = page.locator(".page-copy details");
  const source = await readFile(new URL("../examples/outcome-inventory/garden.model",import.meta.url),"utf8");
  for (const [name,expected] of [["garden.model",source],["late-hail.model",
    source.replace("when hailPossible","when watered and hailPossible")
      .replace("in HailWithShed expect violation","in HailWithShed expect holds")]] as const) {
    const href = await page.locator('article a[download][href$="/'+name+'"]').getAttribute("href");
    assert(href, "Missing Garden model download");
    const response = await getSiteAsset(page.request,new URL(href,page.url()).href);
    assert.equal(await response.text(),expected);
  }
  await expect(run).toBeVisible();
  await run.evaluate(button=>{
    (button as HTMLButtonElement).click();
    document.querySelector<HTMLButtonElement>("#garden-stop")!.click();
  });
  await expect(status).toHaveText("Cancelled.");
  await expect(run).toBeFocused();
  await run.press("Enter");
  await expect(status).toContainText("One failure replayed",{timeout:35000});
  await expect(detail).toBeFocused();
  assert.deepEqual(storms("off"),[3,0,0]);
  assert.deepEqual(storms("late"),[4,1,0]);
  const [,all,dry] = storms("any");
  await expect(detail.locator("li")).toContainText([
    "No hail transitions",dry+" of "+all+" hail transitions while dry","none while dry"
  ]);
  await expect(detail).toContainText("hailFalls → fetchTools → repeat the dry state forever");
  await expect(preview.locator("pre")).toContainText("Hail at any time · violation");
  assert(await detail.evaluate(el=>el.scrollWidth<=el.clientWidth));
  const share = page.locator("#garden-lab + .guided-copy summary");
  await share.press("Enter");
  await expect(share).toBeFocused();
  const include = preview.getByRole("button",{name:"Copy with guided results"});
  await expect(include).toBeEnabled();
  await expect(include).toBeInViewport({ratio:1});
  await page.evaluate(()=>Object.defineProperty(navigator,"clipboard",{configurable:true,value:{
    writeText:async ()=>{throw Error("No clipboard");}
  }}));
  await include.press("Enter");
  const manual = preview.getByRole("textbox");
  await expect(manual).toBeFocused();
  await expect(manual).toHaveValue(/Hail at any time · violation/);
  await expect(share).toBeInViewport();
  const plain = page.getByRole("button",{name:"Copy to Markdown",exact:true});
  await plain.press("Enter");
  const pageOnly = page.getByRole("textbox",{name:"Markdown for manual copying"});
  await expect(pageOnly).toBeFocused();
  await expect(pageOnly).not.toHaveValue(/Hail at any time · violation/);
  await page.evaluate(()=>{
    navigator.clipboard.writeText = () => new Promise<void>((_,reject)=>{window.denyCopy=reject;});
  });
  await include.press("Enter");
  await run.focus();
  await page.evaluate(()=>window.denyCopy!(Error("Delayed denial")));
  await expect(manual).toBeVisible();
  await expect(run).toBeFocused();
  await lab.locator("#garden-cutoff").press("Enter");
  await expect(status).toContainText("work limit",{timeout:35000});
  await expect(detail).toContainText("remains unresolved");
  await expect(pageOnly).toHaveCount(0);
  await expect(preview.locator("pre")).not.toContainText("violation");

  await page.evaluate(refreshLessonSummaries);
  // Alter only the message returned by the real worker. A valid replay
  // cannot establish different coverage counts or a different scenario.
  await page.evaluate(()=>{
    function record(value: unknown): Record<string, unknown> | undefined {
      if (!value || typeof value !== "object" || Array.isArray(value)) return undefined;
      return value as Record<string, unknown>;
    }

    function matchingRow(rows: unknown, field: string, label: string): Record<string, unknown> {
      const row: unknown = Array.isArray(rows) ? rows.find((entry: unknown) => record(entry)?.[field] === label) : undefined;
      const fields = record(row);
      if (!fields) throw Error("Missing Garden evidence for " + label);
      return fields;
    }

    const pendingKind = "pending_coverage_v1" satisfies PendingReport["kind"];
    window.Worker = class extends Worker {
      constructor(...args: ConstructorParameters<typeof Worker>) {
        super(...args);
        this.addEventListener("message",async (event: MessageEvent<unknown>)=>{
          if (!event.isTrusted) return;
          const data = record(event.data);
          const mutation = window.alter;
          if (!data || !mutation || window.changed === undefined) return;
          const raw = data["raw"];
          const packet = typeof raw === "string" && raw ? record(JSON.parse(raw)) : undefined;
          const report = record(packet ? packet["report"] : data["report"]);
          if (!report) return;
          const before = window.changed;
          if (report["kind"] === pendingKind && report["scenario"] === "HailWithShed") {
            if (mutation === "zero" && report["verdict"] === "cutoff") {
              matchingRow(report["rows"],"action","hailFalls")["named"] = "1";
              window.changed++;
            }
            if ((mutation === "budget" || mutation === "undercharge") && report["verdict"] === "holds") {
              report["work"] = mutation === "undercharge" ? "1" : "100001";
              window.changed++;
            }
          }
          if (mutation === "counts" && report["kind"] === pendingKind && report["verdict"] === "violation") {
            Object.assign(matchingRow(report["rows"],"action","hailFalls"),{named:"5",pending:"4"});
            window.changed++;
          }
          const result = record(report["result"]);
          const selection = record(result?.["selection"]);
          if (mutation === "binding" && selection?.["scenario"] === "HailWithShed" &&
              result?.["verdict"] === "holds") {
            const binding = matchingRow(selection["bindings"],"name","hailPossible");
            const value = record(binding["value"]);
            if (!value) throw Error("Missing Garden binding value");
            value["value"] = false;
            window.changed++;
          }
          // Keep the transport check valid so the lesson must still reject
          // a plausible but wrong table. Synthetic events skip this hook.
          if (packet && window.changed !== before) {
            event.stopImmediatePropagation();
            const changed = JSON.stringify(packet);
            data["raw"] = changed;
            const hash = await crypto.subtle.digest("SHA-256",new TextEncoder().encode(changed));
            data["presentation_sha256"] = Array.from(new Uint8Array(hash),
              b=>b.toString(16).padStart(2,"0")).join("");
            this.dispatchEvent(new MessageEvent("message",{data}));
          }
        });
      }
    };
  });
  const accepted: Mutation[] = [];
  for (const mutation of ["counts","binding","zero","budget","undercharge"] as const) {
    await page.evaluate(name=>{window.alter=name;window.changed=0;},mutation);
    await (mutation === "zero" ? lab.locator("#garden-cutoff") : run).press("Enter");
    await expect(run).toBeEnabled({timeout:35000});
    assert.equal(await page.evaluate(()=>window.changed),1);
    if (!(await status.innerText()).includes("Could not verify")) accepted.push(mutation);
    else {
      await expect(detail).toBeHidden();
      await expect(preview).toBeHidden();
      await expect(preview.locator("pre")).toHaveText("");
    }
  }
  assert.deepEqual(accepted,[],"Published substituted Garden evidence: "+accepted);
}

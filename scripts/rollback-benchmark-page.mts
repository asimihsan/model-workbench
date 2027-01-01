import type { ContrastReply } from "@workbench/contrast-reply";
import type { InvariantCoverageReply } from "@workbench/invariant-coverage-reply";
import type { OrdinaryCheckReply } from "@workbench/ordinary-check-reply";
import type { ReplayReply } from "@workbench/replay-reply";
import type { WorkerResponse } from "@workbench/worker-response";

type MemorySample = { type: "memory-sample"; requestType: "ready" | "result"; wasmBytes: number | null };
type WorkerEvent = { now: number; type: WorkerResponse["type"]; id: string | null | undefined };
type CheckReport = Extract<Extract<OrdinaryCheckReply, { ok: true }>["report"], { kind: "check" }>;
type GuidedReply = OrdinaryCheckReply | ReplayReply | ContrastReply | InvariantCoverageReply;
type WorkspaceReply = OrdinaryCheckReply | ReplayReply | ContrastReply;
type WorkspaceReport = Extract<WorkspaceReply, { ok: true }>["report"];

declare global {
  interface Window {
    samples: [MemorySample["requestType"], MemorySample["wasmBytes"]][];
    events: WorkerEvent[];
  }
}

// Run inside the page. Keep the memory probe out of the timed journeys.
export function observeWorker(probe: boolean) {
  window.samples = [];
  window.events = [];
  const Native = window.Worker;
  window.Worker = class extends Native {
    constructor(url: string | URL, options?: WorkerOptions) {
      super(probe ? new URL("../capacity-worker.mjs", url) : url, options);
      // The probe dynamically imports the real worker. Its message handler
      // is installed only after import, so hold the first request until ready.
      const send = this.postMessage.bind(this);
      const queued: unknown[] = [];
      if (probe) this.postMessage = (data: unknown) => { queued.push(data); };
      this.addEventListener("message", event => {
        const now = performance.now();
        const message: WorkerResponse | MemorySample = JSON.parse(event.data);
        if (message.type === "memory-sample") {
          event.stopImmediatePropagation();
          window.samples.push([message.requestType, message.wasmBytes]);
        } else {
          window.events.push({now, type:message.type, id:"id" in message ? message.id : undefined});
          if (probe && message.type === "ready") {
            this.postMessage = send;
            for (const data of queued) send(data);
          }
        }
      });
    }
  };
}

export async function guidedJourney(source: string) {
  const get = <Element extends HTMLElement = HTMLElement>(id: string) =>
    document.getElementById("lesson-" + id) as Element;
  if (get<HTMLTextAreaElement>("source").value !== source) throw Error("Wrong exercise source");
  const rows = [];
  let witness: string | undefined;
  let trace: string | undefined;
  const expected = ["violation", "Replay verified", "blocked at call 3", "holds · 6 states"];
  const journeyStart = performance.now();
  for (const [index, text] of expected.entries()) {
    window.events = [];
    const start = performance.now();
    get("run").click();
    const output = get("result");
    await new Promise<void>((resolve, reject) => {
      const observer = new MutationObserver(() => {
        if (output.textContent === "Checking…") return;
        observer.disconnect();
        clearTimeout(timer);
        resolve();
      });
      const timer = setTimeout(() => {observer.disconnect(); reject(Error("No result at step " + index + " " + JSON.stringify(window.events)));}, 15000);
      observer.observe(output, {childList:true});
    });
    const dom = performance.now() - start;
    await new Promise<number>(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const frame = performance.now() - start;
    if (!output.textContent?.includes(text)) throw Error(output.textContent ?? "");
    const reply: GuidedReply = JSON.parse(get("evidence").textContent ?? "");
    if (reply.ok !== true) throw Error("Missing successful guided result");
    const r = reply.report;
    if (index === 0) {
      if (r.kind !== "check" || !r.witness || !r.trace || r.outcome !== "violation") throw Error("Missing failure");
      witness = JSON.stringify(r.witness);
      trace = r.trace;
    }
    if (index === 1 && (r.kind !== "replay" || JSON.stringify(r.witness) !== witness)) throw Error("Replay differs");
    if (index === 2 && (r.kind !== "contrast" || r.baseline.replay?.trace !== trace || r.status !== "complete")) {
      throw Error("Different baseline or incomplete contrast");
    }
    if (index === 3) {
      // Historical pages checked FIFO without observing its implication.
      if (r.kind === "invariant_coverage_v1") {
        if (r.verdict !== "holds" || r.branches.status !== "observed" || r.branches.exhaustive !== true ||
            JSON.stringify(r.branches.sites.map(site => site.entered)) !== "[[true,true]]") {
          throw Error("Missing exercised FIFO guarantee");
        }
      } else if (r.kind !== "check" || r.outcome !== "holds") throw Error("Missing FIFO verification");
    }
    const events = window.events.map(({type, now, id}) => ({type, ms:now-start, id}));
    rows.push({events, dom, frame, work:"work" in r ? r.work : r.stats.work});
  }
  if (trace === undefined || witness === undefined) throw Error("Missing guided execution");
  return {rows, samples:window.samples, execution:{trace, witness},
    journeyFrameMs:performance.now()-journeyStart};
}


export async function workspaceJourney(source: string) {
  const byId = <Element extends HTMLElement = HTMLElement>(id: string) =>
    document.getElementById("workspace-" + id) as Element;
  const result = byId("result");
  const rows = [];
  let saved: CheckReport | undefined;
  (document.getElementById("lesson-workspace") as HTMLDetailsElement).open = true;
  function set(id: string, value: string) {
    byId<HTMLInputElement | HTMLSelectElement>(id).value = value;
    byId(id).dispatchEvent(new Event("input", {bubbles:true}));
  }
  async function measure(element: HTMLElement, expected: string, action: () => void) {
    window.events = [];
    const start = performance.now();
    await new Promise<void>((resolve, reject) => {
      const observer = new MutationObserver(() => {
        if (!element.textContent?.includes(expected)) return;
        observer.disconnect();
        clearTimeout(timer);
        resolve();
      });
      const timer = setTimeout(() => {
        observer.disconnect();
        reject(Error("Expected " + expected + ", saw " + element.textContent));
      }, 15000);
      observer.observe(element, {childList:true});
      action();
    });
    const dom = performance.now() - start;
    await new Promise<number>(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const frame = performance.now() - start;
    const events = window.events.map(({type, now, id}) => ({type, ms:now-start, id}));
    return {dom, frame, events};
  }

  const input = byId<HTMLInputElement>("model");
  const journeyStart = performance.now();
  const files = new DataTransfer();
  files.items.add(new File([source], "rollback.model", {type:"text/plain"}));
  const opened = await measure(byId("declaration-status"), "Loaded declared checks", () => {
    input.files = files.files;
    input.dispatchEvent(new Event("change", {bubbles:true}));
  });
  if (byId<HTMLInputElement>("scenario").value !== "reorderable" || byId<HTMLInputElement>("property").value !== "ConvergedWhenQuiescent") {
    throw Error("Workspace changed the selected declared check.");
  }
  rows.push({step:"open_and_read", ...opened, work:null});
  async function run(step: string, expected: string, validate: (report: WorkspaceReport) => void) {
    const row = await measure(result, expected, () => byId("run").click());
    const reply: WorkspaceReply = JSON.parse(byId("evidence").textContent ?? "");
    if (reply.ok !== true) throw Error("Missing successful workspace result");
    const r = reply.report;
    validate(r);
    rows.push({step, ...row, work:"work" in r ? r.work : r.stats.work});
  }
  await run("check", "Saved the execution.", report => {
    if (report.kind !== "check" || report.outcome !== "violation" || report.stats.states !== "8" || !report.trace) throw Error("Wrong check.");
    saved = report;
  });
  set("operation", "replay");
  await run("replay", "Replay verified.", report => {
    if (report.kind !== "replay" || JSON.stringify(report.witness) !== JSON.stringify(saved?.witness)) {
      throw Error("Wrong replay.");
    }
  });
  set("operation", "contrast");
  await run("contrast", "Independent fifo check · holds", report => {
    if (report.kind !== "contrast" || report.baseline.replay?.trace !== saved?.trace || report.status !== "complete"
        || !("disposition" in report.assessment) || report.assessment.disposition !== "blocked"
        || !("path" in report.assessment) || report.assessment.path?.blocked_step?.call !== 3
        || report.alternative.result?.outcome !== "holds") {
      throw Error("Wrong contrast.");
    }
  });
  set("operation", "check");
  set("scenario", "fifo");
  await run("independent_check", "fifo · ConvergedWhenQuiescent · holds", report => {
    if (report.kind !== "check" || report.outcome !== "holds" || report.stats.states !== "6") throw Error("Wrong alternative check.");
  });
  if (!saved?.trace) throw Error("Missing saved workspace execution");
  return {rows, samples:window.samples, execution:{trace:saved.trace, witness:JSON.stringify(saved.witness)},
    journeyFrameMs:performance.now()-journeyStart};
}

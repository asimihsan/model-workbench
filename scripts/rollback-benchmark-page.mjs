// Run inside the page. Keep the memory probe out of the timed journeys.
export function observeWorker(probe) {
  window.samples = [];
  window.events = [];
  const Native = window.Worker;
  window.Worker = class extends Native {
    constructor(url, options) {
      super(probe ? new URL("../capacity-worker.mjs", url) : url, options);
      // The probe dynamically imports the real worker. Its message handler
      // is installed only after import, so hold the first request until ready.
      const send = this.postMessage.bind(this);
      const queued = [];
      if (probe) this.postMessage = data => queued.push(data);
      this.addEventListener("message", event => {
        const now = performance.now();
        const message = JSON.parse(event.data);
        if (message.type === "memory-sample") {
          event.stopImmediatePropagation();
          window.samples.push([message.requestType, message.wasmBytes]);
        } else {
          window.events.push({now, type:message.type, id:message.id});
          if (probe && message.type === "ready") {
            this.postMessage = send;
            for (const data of queued) send(data);
          }
        }
      });
    }
  };
}

export async function guidedJourney(source) {
  const get = id => document.getElementById("lesson-" + id);
  if (get("source").value !== source) throw Error("Wrong exercise source");
  const rows = [];
  let witness, trace;
  const expected = ["violation", "Replay verified", "blocked at call 3", "holds · 6 states"];
  const journeyStart = performance.now();
  for (const [index, text] of expected.entries()) {
    window.events = [];
    const start = performance.now();
    get("run").click();
    const output = get("result");
    await new Promise((resolve, reject) => {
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
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const frame = performance.now() - start;
    if (!output.textContent.includes(text)) throw Error(output.textContent);
    const r = JSON.parse(get("evidence").textContent).report;
    if (index === 0) {
      if (!r.witness || !r.trace || r.outcome !== "violation") throw Error("Missing failure");
      witness = JSON.stringify(r.witness);
      trace = r.trace;
    }
    if (index === 1 && JSON.stringify(r.witness) !== witness) throw Error("Replay differs");
    if (index === 2 && (r.baseline.replay.trace !== trace || r.status !== "complete")) {
      throw Error("Different baseline or incomplete contrast");
    }
    if (index === 3) {
      // Historical pages checked FIFO without observing its implication.
      if (r.kind === "invariant_coverage_v1") {
        if (r.verdict !== "holds" || r.branches.exhaustive !== true ||
            JSON.stringify(r.branches.sites.map(site => site.entered)) !== "[[true,true]]") {
          throw Error("Missing exercised FIFO guarantee");
        }
      } else if (r.kind !== "check" || r.outcome !== "holds") throw Error("Missing FIFO verification");
    }
    const events = window.events.map(({type, now, id}) => ({type, ms:now-start, id}));
    rows.push({events, dom, frame, work:r.work ?? r.stats.work});
  }
  return {rows, samples:window.samples, execution:{trace, witness},
    journeyFrameMs:performance.now()-journeyStart};
}


export async function workspaceJourney(source) {
  const byId = id => document.getElementById("workspace-" + id);
  const result = byId("result");
  const rows = [];
  let saved;
  document.getElementById("lesson-workspace").open = true;
  function set(id, value) {
    byId(id).value = value;
    byId(id).dispatchEvent(new Event("input", {bubbles:true}));
  }
  async function measure(element, expected, action) {
    window.events = [];
    const start = performance.now();
    await new Promise((resolve, reject) => {
      const observer = new MutationObserver(() => {
        if (!element.textContent.includes(expected)) return;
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
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const frame = performance.now() - start;
    const events = window.events.map(({type, now, id}) => ({type, ms:now-start, id}));
    return {dom, frame, events};
  }

  const input = byId("model");
  const journeyStart = performance.now();
  const files = new DataTransfer();
  files.items.add(new File([source], "rollback.model", {type:"text/plain"}));
  const opened = await measure(byId("declaration-status"), "Loaded declared checks", () => {
    input.files = files.files;
    input.dispatchEvent(new Event("change", {bubbles:true}));
  });
  if (byId("scenario").value !== "reorderable" || byId("property").value !== "ConvergedWhenQuiescent") {
    throw Error("Workspace changed the selected declared check.");
  }
  rows.push({step:"open_and_read", ...opened, work:null});
  async function run(step, expected, validate) {
    const row = await measure(result, expected, () => byId("run").click());
    const r = JSON.parse(byId("evidence").textContent).report;
    validate(r);
    rows.push({step, ...row, work:r.work ?? r.stats.work});
  }
  await run("check", "Saved the execution.", report => {
    if (report.outcome !== "violation" || report.stats.states !== "8" || !report.trace) throw Error("Wrong check.");
    saved = report;
  });
  set("operation", "replay");
  await run("replay", "Replay verified.", report => {
    if (report.kind !== "replay" || JSON.stringify(report.witness) !== JSON.stringify(saved.witness)) {
      throw Error("Wrong replay.");
    }
  });
  set("operation", "contrast");
  await run("contrast", "Independent fifo check · holds", report => {
    if (report.baseline.replay.trace !== saved.trace || report.status !== "complete"
        || report.assessment.disposition !== "blocked" || report.assessment.path.blocked_step.call !== 3
        || report.alternative.result.outcome !== "holds") {
      throw Error("Wrong contrast.");
    }
  });
  set("operation", "check");
  set("scenario", "fifo");
  await run("independent_check", "fifo · ConvergedWhenQuiescent · holds", report => {
    if (report.outcome !== "holds" || report.stats.states !== "6") throw Error("Wrong alternative check.");
  });
  return {rows, samples:window.samples, execution:{trace:saved.trace, witness:JSON.stringify(saved.witness)},
    journeyFrameMs:performance.now()-journeyStart};
}

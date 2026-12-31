import {receiptResult, shorteningResult} from "./tool-evidence.js";
// One transient worker per explicit request. Never let a detached result
// publish into its replacement or retain a running worker after edits.
const active = new WeakMap();

function button(label, action) {
  const control = document.createElement("button");
  control.textContent = label;
  control.onclick = action;
  return control;
}

function save(text, filename = "execution.mmd") {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob([text], {type:filename.endsWith(".json") ? "application/json;charset=utf-8" : "text/plain;charset=utf-8"}));
  link.download = filename;
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
}

// Keep the execution and the model identifiable without copying the model
// or embedding the trace. Only the renderer output enters the code block.
function markdownControls(report, current) {
  const {steps, work, source_sha256, trace_sha256, mermaid} = report;
  const fence = "`".repeat(Math.max(3, ...Array.from(mermaid.matchAll(/`+/g), m => m[0].length + 1)));
  const markdown = [
    "### Replayed execution",
    "",
    `Strict replay verified one execution (${steps} ${steps === 1 ? "step" : "steps"}, ${work} work units). This does not establish safety.`,
    "",
    fence + "mermaid",
    mermaid + fence,
    "",
    "- Model SHA-256 `" + source_sha256 + "`",
    "- Trace SHA-256 `" + trace_sha256 + "`",
    "",
    "Keep the exact model and trace to reproduce this replay.",
    "",
  ].join("\n");
  const feedback = document.createElement("span");
  feedback.setAttribute("role", "status");
  const copy = button("Copy as Markdown", async () => {
    if (!current() || copy.getAttribute("aria-disabled") === "true") return;
    copy.setAttribute("aria-disabled", "true");
    feedback.textContent = "Copying diagram…";
    try {
      await navigator.clipboard.writeText(markdown);
      if (current()) feedback.textContent = "Diagram copied as Markdown.";
    } catch {
      if (current()) {
        feedback.textContent = "Clipboard unavailable. Save the Markdown instead.";
        download.hidden = false;
      }
    } finally {
      copy.removeAttribute("aria-disabled");
    }
  });
  const download = button("Save Markdown", () => save(markdown, "execution.md"));
  download.hidden = true;
  return [copy, download, feedback];
}

export function draw(host, source, trace, work_limit, operation = "replay_diagram", detail = "explained") {
  const render = operation === "replay_diagram";
  const shorten = operation === "local_shorten";
  active.get(host)?.();
  let worker, timer, frame, port;
  const status = host.querySelector("[role=status]");
  const controls = host.querySelector(".replay-controls");
  const trigger = document.getElementById(shorten ? "shorten-loop" : render ? "draw-replay" : "replay-witness");
  status.textContent = shorten ? "Checking for exact loop repetitions…" : "Replaying this execution…";
  const watch = new MutationObserver(() => { if (!host.isConnected) close(); });
  const close = () => {
    clearTimeout(timer);
    watch.disconnect();
    worker?.terminate();
    port?.close();
    active.delete(host);
    if (document.activeElement === cancel && host.isConnected) trigger?.focus();
    controls.replaceChildren();
  };
  active.set(host, close);
  watch.observe(document.body, {childList:true,subtree:true});
  const cancel = button(shorten ? "Cancel shortening" : render ? "Cancel diagram" : "Cancel replay", () => {
    close();
    status.textContent = shorten ? "Original execution kept." : render
      ? (cancel.textContent === "Close diagram" ? "Diagram closed." : "Diagram cancelled.")
      : "Replay cancelled.";
  });
  controls.replaceChildren(cancel);
  const current = () => host.isConnected && active.get(host) === close;
  const fail = message => {
    if (!current()) return;
    close();
    status.textContent = message;
  };
  const label = shorten ? "Loop shortening" : render ? "Diagram" : "Replay";
  const unavailable = () => fail(label + " unavailable. Inspect the witness below or try again.");
  timer = setTimeout(() => fail(label + " timed out. The check result is unchanged."), 30000);
  try {
    worker = new Worker(new URL("./tool-worker.js", import.meta.url), {type:"module"});
    worker.onerror = worker.onmessageerror = unavailable;
    worker.onmessage = async ({data}) => {
      worker.terminate();
      if (!current()) return;
      if (shorten || render) {
        try {
          data = render
            ? await receiptResult(data,{operation,source,trace,work_limit,detail})
            : await shorteningResult(data,{source,trace,work_limit},true);
        } catch { return unavailable(); }
        if (!current()) return;
      }
      if (data?.status === "diagnostic") return fail(label + " unavailable. " + data.message);
      if (shorten) {
        const outcome = data?.report?.outcome;
        if (!outcome || outcome.status !== data.status) return unavailable();
        const cost = data.report.work + " work units.";
        if (data.status === "cutoff") {
          const phase = {original_replay:"the original replay",repetition_scan:"the repetition scan",
            retained_replay:"replay of the shorter trace"}[outcome.phase];
          return fail("Work limit reached during " + phase + ". Original execution kept. " + cost);
        }
        if (data.status === "unchanged") {
          return fail("Replay verified. No exact loop repetition found. " + cost);
        }
        if (data.status !== "shortened" || typeof outcome.trace !== "string") return unavailable();
        clearTimeout(timer);
        status.textContent = "Replayed both traces. Reduced " + outcome.original_steps + " steps to " +
          outcome.retained_steps + ". The original stays on screen. Only exact repetitions were removed. A shorter path may exist. " + cost;
        const download = button("Save shorter trace", () => {
          if (current()) save(outcome.trace,"shorter.trace.json");
        });
        const restoreFocus = document.activeElement === cancel;
        controls.replaceChildren(download);
        if (restoreFocus) download.focus();
        return;
      }
      if (!render) {
        if (data?.status !== "replay_receipt") return unavailable();
        const count = data.steps;
        close();
        status.textContent = `Replay verified · ${count} ${count === 1 ? "step" : "steps"} · ${data.work} work units. This confirms one execution.`;
        return;
      }
      if (data?.status === "output_limit") return fail("Diagram report exceeds 64 KiB. Export with replay --mermaid.");
      if (data?.status !== "replayed_diagram" || typeof data.report?.mermaid !== "string") return unavailable();
      const {mermaid, steps, work} = data.report;
      status.textContent = "Drawing the replayed execution…";
      const alternate = document.createElement("details");
      const summary = document.createElement("summary");
      summary.textContent = "Mermaid source";
      const code = document.createElement("pre");
      code.textContent = mermaid;
      alternate.append(summary, code);
      // Only fixed, local script paths enter the isolated document. Send
      // the generated text as data once the renderer is ready.
      frame = document.createElement("iframe");
      frame.title = "Replayed execution sequence diagram";
      frame.sandbox = "allow-scripts";
      frame.srcdoc = `<!doctype html><html lang="en"><head>
        <meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'self'; img-src blob:; style-src 'unsafe-inline'">
        <script src="./mermaid.min.js"></script><script src="./mermaid-frame.js"></script></head><body></body></html>`;
      const channel = new MessageChannel();
      port = channel.port1;
      const finishDrawing = drawn => {
        if (!current()) return;
        clearTimeout(timer);
        port.close();
        cancel.textContent = "Close diagram";
        if (drawn !== true) frame.remove();
        status.textContent = drawn === true
          ? `Replayed ${steps} steps · ${work} work units. This diagram explains one execution.`
          : "Could not render the diagram. The replayed Mermaid text is available below.";
      };
      clearTimeout(timer);
      timer = setTimeout(() => finishDrawing(false), 30000);
      port.onmessage = event => finishDrawing(event.data);
      frame.addEventListener("load", () => {
        if (current()) frame.contentWindow.postMessage(mermaid, "*", [channel.port2]);
      }, {once:true});
      const toggle = button(detail === "full" ? "Show changes only" : "Show initial state and bindings", () => {
        if (!current()) return;
        draw(host, source, trace, work_limit, "replay_diagram", detail === "full" ? "explained" : "full");
        controls.querySelector("button")?.focus();
      });
      controls.append(toggle, button("Save Mermaid", () => save(mermaid)),
        ...markdownControls(data.report, current), frame, alternate);
    };
    worker.postMessage({operation, source, trace, work_limit, ...(render ? {detail} : {})});
  } catch { unavailable(); }
}

// One transient worker per explicit request. Never let a detached result
// publish into its replacement or retain a running worker after edits.
const active = new WeakMap();

function button(label, action) {
  const control = document.createElement("button");
  control.textContent = label;
  control.onclick = action;
  return control;
}

function save(text) {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob([text], {type:"text/plain;charset=utf-8"}));
  link.download = "execution.mmd";
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
}

export function draw(host, source, trace, work_limit, render = true, detail = "explained") {
  active.get(host)?.();
  let worker, timer, frame, port;
  const status = host.querySelector("[role=status]");
  const controls = host.querySelector(".replay-controls");
  const trigger = document.getElementById(render ? "draw-replay" : "replay-witness");
  status.textContent = "Replaying this execution…";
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
  const cancel = button(render ? "Cancel diagram" : "Cancel replay", () => {
    close();
    status.textContent = render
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
  const label = render ? "Diagram" : "Replay";
  const unavailable = () => fail(label + " unavailable. Inspect the witness below or try again.");
  timer = setTimeout(() => fail(label + " timed out. The check result is unchanged."), 30000);
  try {
    worker = new Worker(new URL("./tool-worker.js", import.meta.url), {type:"module"});
    worker.onerror = worker.onmessageerror = unavailable;
    worker.onmessage = ({data}) => {
      worker.terminate();
      if (!current()) return;
      if (data?.status === "diagnostic") return fail(label + " unavailable. " + data.message);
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
        draw(host, source, trace, work_limit, true, detail === "full" ? "explained" : "full");
        controls.querySelector("button")?.focus();
      });
      controls.append(toggle, button("Save Mermaid", () => save(mermaid)), frame, alternate);
    };
    worker.postMessage({operation:render ? "replay_diagram" : "local_replay", source, trace, work_limit, ...(render ? {detail} : {})});
  } catch { unavailable(); }
}

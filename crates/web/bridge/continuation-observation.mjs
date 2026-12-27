// Runs in the browser through addInitScript. Observe without changing packets.
export function installObservation() {
  const post = Worker.prototype.postMessage;
  let workerCount = 0;
  let active;
  let lastCheck;
  let pause;
  let pausedWorker;
  const workers = new WeakMap();
  const selectors = {
    choices: ".continuation-choices",
    branch: "#continuation-verdict",
    replay: "#continuation-replay-result",
  };

  function inspect() {
    if (!active?.exchange) return;
    const exchange = active.exchange;
    const report = exchange.response.report;
    if (!exchange.response.ok || report?.completeness === "cutoff" || report?.outcome === "cutoff") {
      active.finish(exchange);
      return;
    }
    const element = document.querySelector(selectors[active.operation]);
    if (!element || element === active.previous || document.querySelector("#continuation-list")?.disabled) return;
    const rendered = active.operation === "choices"
      ? element.children.length === report.choices?.length
      : active.operation === "branch"
        ? element.dataset.outcome === report.outcome
        : element.textContent.startsWith("Replay validated");
    if (rendered) active.finish({ ...exchange, elapsedMs: performance.now() - active.started });
  }

  Worker.prototype.postMessage = function (packet, ...args) {
    if (!workers.has(this)) {
      const pending = new Map();
      const worker = ++workerCount;
      workers.set(this, { pending, worker });
      this.addEventListener("message", event => {
        const received = performance.now();
        if (typeof event.data !== "string") return;
        const message = JSON.parse(event.data);
        if (message.type !== "result" && message.type !== "error") return;
        const origin = pending.get(message.id);
        if (!origin || origin.revision !== message.revision) return;
        pending.delete(message.id);
        const response = message.response
          ? JSON.parse(message.response)
          : { ok: false, error: message.message };
        if (origin.request.operation === "check") lastCheck = { request: origin.request, response, worker };
        if (active?.id !== message.id || active.worker !== this) return;
        active.exchange = {
          request: origin.request, response, worker,
          replyMs: received - active.started,
        };
        inspect();
      }, { capture: true });
    }
    if (typeof packet === "string") {
      const envelope = JSON.parse(packet);
      if (typeof envelope.request === "string") {
        const request = JSON.parse(envelope.request);
        const { pending, worker } = workers.get(this);
        // Hold only the untimed request used to cancel the old Worker.
        if (pause && request.operation === "continuation" && request.command.kind === pause) {
          pause = undefined;
          pausedWorker = worker;
          return;
        }
        pending.set(envelope.id, { request, revision: envelope.revision });
        const command = ({ choices: "choices", branch: "check" })[active?.operation];
        if (active && (
          (request.operation === "continuation" && request.command.kind === command) ||
          (active.operation === "replay" && request.operation === "replay")
        )) {
          active.id = envelope.id;
          active.worker = this;
        }
      }
    }
    return post.call(this, packet, ...args);
  };

  window.continuationBenchmark = {
    lastCheck: () => lastCheck,
    pauseNext(command) {
      pause = command;
      pausedWorker = undefined;
    },
    pausedWorker: () => pausedWorker,
    observe(selector, operation) {
      return new Promise((resolve, reject) => {
        const button = document.querySelector(selector);
        if (active || !button || button.disabled) {
          reject(new Error(`Unavailable control ${selector}`));
          return;
        }
        const previous = document.querySelector(selectors[operation]);
        const observer = new MutationObserver(inspect);
        function cleanup() {
          active = undefined;
          clearTimeout(timeout);
          observer.disconnect();
        }
        const timeout = setTimeout(() => {
          cleanup();
          reject(new Error(`No matching ${operation} render within 15 seconds`));
        }, 15_000);
        active = {
          operation, previous,
          finish(value) { cleanup(); resolve(value); },
        };
        observer.observe(document.body, { subtree: true, childList: true, attributes: true });
        active.started = performance.now();
        button.click();
      });
    },
  };
}

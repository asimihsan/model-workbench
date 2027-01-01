import type {CheckRequest} from "@workbench/check-request";
import type {ContinuationRequest} from "@workbench/continuation-request";
import type {ReplayRequest} from "@workbench/replay-request";

export type TrackedRequest = CheckRequest | ContinuationRequest | ReplayRequest;
export type Operation = "choices" | "branch" | "replay";

type Report = {choices?: unknown[]; outcome?: unknown; completeness?: unknown; work?: unknown};
type Reply = {ok: boolean; report?: Report; error?: unknown};
type Origin = {request: TrackedRequest; revision: string};
type WorkerState = {pending: Map<string, Origin>; worker: number};

export interface Observation {
  request: TrackedRequest;
  response: Reply;
  worker: number;
  replyMs?: number;
  elapsedMs?: number;
}

interface Active {
  operation: Operation;
  previous: Element | null;
  finish(value: Observation): void;
  started?: number;
  id?: string;
  worker?: Worker;
  exchange?: Observation;
}

interface Observer {
  lastCheck(): Observation | undefined;
  pauseNext(command: ContinuationRequest["command"]["kind"]): void;
  pausedWorker(): number | undefined;
  observe(selector: string, operation: Operation): Promise<Observation>;
}

declare global {
  interface Window {
    continuationBenchmark: Observer;
  }
}

// Runs in the browser through addInitScript. Observe without changing packets.
export function installObservation() {
  const post = Worker.prototype.postMessage;
  let workerCount = 0;
  let active: Active | undefined;
  let lastCheck: Observation | undefined;
  let pause: ContinuationRequest["command"]["kind"] | undefined;
  let pausedWorker: number | undefined;
  const workers = new WeakMap<Worker,WorkerState>();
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
    const element = document.querySelector<HTMLElement>(selectors[active.operation]);
    if (!element || element === active.previous || document.querySelector<HTMLButtonElement>("#continuation-list")?.disabled) return;
    const rendered = active.operation === "choices"
      ? element.children.length === report?.choices?.length
      : active.operation === "branch"
        ? element.dataset["outcome"] === report?.outcome
        : element.textContent?.startsWith("Replay validated");
    if (rendered) active.finish({ ...exchange, elapsedMs: performance.now() - active.started! });
  }

  Worker.prototype.postMessage = function (this: Worker, packet: unknown) {
    if (!workers.has(this)) {
      const pending = new Map<string,Origin>();
      const worker = ++workerCount;
      workers.set(this, { pending, worker });
      this.addEventListener("message", (event: MessageEvent<unknown>) => {
        const received = performance.now();
        if (typeof event.data !== "string") return;
        const message: {type: string; id: string; revision: string; response?: string; message?: string} =
          JSON.parse(event.data);
        if (message.type !== "result" && message.type !== "error") return;
        const origin = pending.get(message.id);
        if (!origin || origin.revision !== message.revision) return;
        pending.delete(message.id);
        const response: Reply = message.response
          ? JSON.parse(message.response)
          : { ok: false, error: message.message };
        if (origin.request.operation === "check") lastCheck = { request: origin.request, response, worker };
        if (!active || active.id !== message.id || active.worker !== this) return;
        active.exchange = {
          request: origin.request, response, worker,
          replyMs: received - active.started!,
        };
        inspect();
      }, { capture: true });
    }
    if (typeof packet === "string") {
      const envelope: {id: string; revision: string; request: string} = JSON.parse(packet);
      if (typeof envelope.request === "string") {
        const request: TrackedRequest = JSON.parse(envelope.request);
        const { pending, worker } = workers.get(this)!;
        // Hold only the untimed request used to cancel the old Worker.
        if (pause && request.operation === "continuation" && request.command.kind === pause) {
          pause = undefined;
          pausedWorker = worker;
          return;
        }
        pending.set(envelope.id, { request, revision: envelope.revision });
        const commands: Partial<Record<Operation,ContinuationRequest["command"]["kind"]>> = {choices:"choices",branch:"check"};
        const command = commands[active?.operation!];
        if (active && (
          (request.operation === "continuation" && request.command.kind === command) ||
          (active.operation === "replay" && request.operation === "replay")
        )) {
          active.id = envelope.id;
          active.worker = this;
        }
      }
    }
    return Reflect.apply(post,this,arguments);
  };

  window.continuationBenchmark = {
    lastCheck: () => lastCheck,
    pauseNext(command) {
      pause = command;
      pausedWorker = undefined;
    },
    pausedWorker: () => pausedWorker,
    observe(selector, operation) {
      return new Promise<Observation>((resolve, reject) => {
        const button = document.querySelector<HTMLButtonElement>(selector);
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

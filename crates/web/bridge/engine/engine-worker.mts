// Synchronous Workbench executes only in this dedicated module Worker.
import init, {WorkbenchSession} from "./engine.js";
import isWorkerRequest from "./validate-worker-request.mjs";
import type {WorkerRequest} from "./worker-request.mjs";
import type {WorkerResponse} from "./worker-response.mjs";

const worker = self as DedicatedWorkerGlobalScope;
const send = (message: WorkerResponse) => self.postMessage(JSON.stringify(message));
const ready = init().then(() => {
  const session = new WorkbenchSession();
  send({type: "ready"});
  return session;
}).catch((error: unknown) => {
  send({type: "error", message: `WASM initialization failed: ${String(error)}`});
  return undefined;
});

type Identity = Pick<WorkerRequest, "id" | "revision">;

function readIdentity(value: unknown): Identity | undefined {
  if (typeof value !== "object" || value === null ||
    !("id" in value) || typeof value.id !== "string" ||
    !("revision" in value) || typeof value.revision !== "string") {
    return undefined;
  }
  return {id: value.id, revision: value.revision};
}

worker.onmessage = async (event: MessageEvent<unknown>) => {
  let identity: Identity | undefined;
  try {
    if (typeof event.data !== "string") throw new TypeError("Invalid Worker request transport");
    const request: unknown = JSON.parse(event.data);
    identity = readIdentity(request);
    if (!isWorkerRequest(request)) throw new TypeError("Invalid Worker request envelope");
    const {id, revision} = request;
    send({type: "started", id, revision});
    const session = await ready;
    if (session === undefined) throw new Error("WASM engine is unavailable");
    const response = session.execute(request.request);
    JSON.parse(response); // Transport failures never impersonate semantic outcomes.
    const digest = session.presentation_sha256();
    send({type: "result", id, revision, response,
      ...(digest === undefined ? {} : {presentation_sha256: digest})});
  } catch (error: unknown) {
    send({type: "error", ...identity, message: String(error)});
  }
};

// Synchronous Workbench executes only in this dedicated module Worker.
import init, { WorkbenchSession } from "./engine.js";
const send = (message) => self.postMessage(JSON.stringify(message));
let session;
const ready = init().then(() => {
  session = new WorkbenchSession();
  send({ type: "ready" });
  return true;
}).catch((error) => {
  send({ type: "error", message: `WASM initialization failed: ${String(error)}` });
  return false;
});

self.onmessage = async (event) => {
  let id;
  let revision;
  try {
    const request = JSON.parse(event.data);
    ({ id, revision } = request);
    if (typeof id !== "string" || typeof revision !== "string" || typeof request.request !== "string") {
      throw new TypeError("Invalid Worker request envelope");
    }
    send({ type: "started", id, revision });
    if (!(await ready)) throw new Error("WASM engine is unavailable");
    const response = session.execute(request.request);
    JSON.parse(response); // Transport failures never impersonate semantic outcomes.
    send({ type: "result", id, revision, response, presentation_sha256: session.presentation_sha256() });
  } catch (error) {
    send({ type: "error", id, revision, message: String(error) });
  }
};

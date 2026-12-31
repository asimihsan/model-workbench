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
    const packet = JSON.parse(response);
    if (packet.ok === true && packet.report?.kind === "replay") {
      const replayInput = JSON.parse(request.request);
      if (replayInput.explain_fairness === true &&
          (!Object.hasOwn(packet.report,"fairness") ||
           !session.matches_replay_evidence(replayInput.source,replayInput.trace,JSON.stringify(packet.report)))) {
        send({type:"result",id,revision,response:JSON.stringify({ok:false,error:{
          kind:"unsupported_response",message:"The Worker returned invalid replay evidence."
        }})});
        return;
      }
    }
    send({ type: "result", id, revision, response });
  } catch (error) {
    send({ type: "error", id, revision, message: String(error) });
  }
};

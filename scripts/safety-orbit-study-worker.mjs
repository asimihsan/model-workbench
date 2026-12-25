import init, { check_safety_study, execute } from "./orbit_engine.js";

self.onmessage = async ({ data }) => {
  try {
    const { source, scenario, property, participant, quotient, limit } = data;
    const wasm = await init();
    const before = wasm.memory.buffer.byteLength;
    const start = performance.now();
    const result = JSON.parse(check_safety_study(
      source, scenario, property, participant, quotient, limit,
    ));
    const elapsed = performance.now() - start;
    const after = wasm.memory.buffer.byteLength;
    const replay = result.trace
      ? JSON.parse(execute(JSON.stringify({
        operation: "replay",
        source,
        trace: result.trace,
        work_limit: String(limit),
      })))
      : null;
    self.postMessage({ result, replay, before, after, elapsed });
  } catch (error) {
    self.postMessage({ error: String(error) });
  }
};

import init, { check_safety_study, execute } from "./orbit_engine.js";
import { sampleStudy } from "./safety-orbit-study-sample.mjs";
import validateReplay from "./validate-replay-reply.mjs";

self.onmessage = async ({ data }) => {
  try {
    self.postMessage(await sampleStudy({ init, check_safety_study, execute }, validateReplay, data));
  } catch (error) {
    self.postMessage({ error: String(error) });
  }
};

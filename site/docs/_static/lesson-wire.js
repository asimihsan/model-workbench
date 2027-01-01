// Load the packaged validators only when a lesson asks the local Worker to run.
const replies = {
  check: () => import("../../workbench/validate-ordinary-check-reply.mjs"),
  contrast: () => import("../../workbench/validate-contrast-reply.mjs"),
  describe: () => import("../../workbench/validate-describe-reply.mjs"),
  invariant_coverage: () => import("../../workbench/validate-invariant-coverage-reply.mjs"),
  replay: () => import("../../workbench/validate-replay-reply.mjs"),
};

export async function workerFrameValidator() {
  return (await import("../../workbench/pkg/validate-worker-response.mjs")).default;
}

export async function lessonReplyValidator(operation) {
  if (!Object.hasOwn(replies, operation)) throw Error("Unknown lesson operation.");
  return (await replies[operation]()).default;
}

export function staleLessonFrame(message, id, revision) {
  return typeof message?.id === "string" &&
    (message.id !== id || (typeof message.revision === "string" && message.revision !== revision));
}

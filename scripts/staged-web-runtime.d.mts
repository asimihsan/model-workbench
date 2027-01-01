export function stagedModule(name: "tool-summary.js"): Promise<
  typeof import("../crates/web/bridge/runtime/tool-summary.js")
>;

export function stagedModule(name: "webmcp.js"): Promise<{
  install: (context: import("../crates/web/bridge/runtime/model-context.js").ModelContext) => Promise<void>;
}>;

export function stagedModule(name: "tool-receipt.js"): Promise<
  typeof import("../crates/web/bridge/runtime/tool-receipt.js")
>;

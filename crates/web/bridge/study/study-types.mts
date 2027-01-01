import type {WireReply} from "./wire-reply.mjs";
import type {studyReply} from "./study-transport.mjs";

type ErrorReply = Extract<WireReply, {ok: false}>["error"];
type OutputCutoff = Extract<ErrorReply, {limit: "output_bytes"}>;
export const outputLimit: OutputCutoff["limit"] = "output_bytes";
// @ts-expect-error A computation cutoff cannot invent a different output marker.
export const wrongLimit: ErrorReply = {kind: "cutoff", limit: "search", message: "work", span: null};
// @ts-expect-error A study batch cannot return a single verified check report.
export const wrongReport: Awaited<ReturnType<typeof studyReply>> = {ok: true, report: {kind: "verified_check"}};

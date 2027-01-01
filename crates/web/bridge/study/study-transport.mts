import type {StudyBatchReport} from "./study-batch-report.mjs";
import type {StudyBatchRequest} from "./study-batch-request.mjs";
import type {WireReply} from "./wire-reply.mjs";
import isStudyRequest from "./validate-study-request.mjs";
import isWireReply from "./validate-wire-reply.mjs";
import {parseWireJson} from "./parse-wire-json.mjs";

type Failure = Extract<WireReply, {ok: false}>;
type StudyReply = Failure | {ok: true; report: StudyBatchReport};
interface Engine {
  execute(request: string): string;
  presentation_sha256(): string | undefined;
}

type ValidateReport = (value: unknown) => value is StudyBatchReport;
type Digest = (value: string) => Promise<string>;

export async function studyReply(engine: Engine, request: StudyBatchRequest,
  validateReport: ValidateReport, digest: Digest): Promise<StudyReply> {
  if (!isStudyRequest(request)) throw new TypeError("Invalid shared safety request");
  const raw = engine.execute(JSON.stringify(request));
  const reply = parseWireJson(raw);
  if (!isWireReply(reply)) throw new TypeError("Invalid shared safety reply");
  if (!reply.ok) return reply;
  if (engine.presentation_sha256() !== await digest(raw)) {
    throw new TypeError("Shared safety reply changed in transit");
  }
  if (!validateReport(reply.report)) throw new TypeError("Invalid shared safety report");
  return {ok: true, report: reply.report};
}

export function isOutputLimit(reply: Failure): boolean {
  return reply.error.kind === "cutoff" && "limit" in reply.error && reply.error.limit === "output_bytes";
}

import type {StudyBatchReport} from "./study-batch-report.mjs";
import type {StudyBatchRequest} from "./study-batch-request.mjs";
import type {WireReply} from "./wire-reply.mjs";
import isStudyRequest from "./validate-study-request.mjs";
import isWireReply from "./validate-wire-reply.mjs";

type Failure = Extract<WireReply, {ok: false}>;
type StudyReply = Failure | {ok: true; report: StudyBatchReport};
interface Engine {
  execute(request: string): string;
  presentation_sha256(): string | undefined;
}

type ValidateReport = (value: unknown) => value is StudyBatchReport;
type Digest = (value: string) => Promise<string>;

function parseReply(raw: string): unknown {
  const reply: unknown = JSON.parse(raw);
  const objects: Set<string>[] = [];
  // The native parser has checked the syntax. Walk the raw string tokens so
  // repeated keys cannot disappear before validation, even when escaped.
  const tokens = /"(?:[^"\\]|\\[\s\S])*"([ \t\r\n]*:)?|[{}]/g;
  for (const match of raw.matchAll(tokens)) {
    const token = match[0];
    const colon = match[1];
    if (token === "{") {
      objects.push(new Set());
    } else if (token === "}") {
      objects.pop();
    } else if (colon !== undefined) {
      const key: string = JSON.parse(token.slice(0, -colon.length));
      const object = objects.at(-1);
      if (!object || object.has(key)) throw new TypeError("Duplicate key in shared safety reply");
      object.add(key);
    }
  }
  return reply;
}

export async function studyReply(engine: Engine, request: StudyBatchRequest,
  validateReport: ValidateReport, digest: Digest): Promise<StudyReply> {
  if (!isStudyRequest(request)) throw new TypeError("Invalid shared safety request");
  const raw = engine.execute(JSON.stringify(request));
  const reply = parseReply(raw);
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

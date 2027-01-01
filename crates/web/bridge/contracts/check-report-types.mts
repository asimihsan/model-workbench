import type {Report, SelectionRequest} from "./check-v2.js";
import type {Envelope} from "./check-all-v2.js";
import {loadCheckValidator} from "./load-check-validator.mjs";

type IsAny<T> = 0 extends (1 & T) ? true : false;

declare const single: Report;
declare const batch: Envelope;
const reportIsAny: IsAny<typeof single> = false;
const rowIsAny: IsAny<Envelope["rows"][number]> = false;
const singleTag: "model-workbench/check/v2" = single.schema;
const batchTag: "model-workbench/check-all/v2" | "model-workbench/check-selection/v1" = batch.schema;
const work: string = single.request.work_limit;
const source: string | null = single.source_sha256;
const pinned: SelectionRequest["pinned"] = undefined;

if (single.status === "checked") {
  const verdict: "holds" | "violation" | "found" | "unreachable" | "instance_found" |
    "instance_not_found" | "no_admissible_configuration" | "cutoff" | "unsupported" = single.result.verdict;
  // @ts-expect-error Only the error arm declares a diagnostic.
  const message: string = single.diagnostic.message;
  void [verdict, message];
} else {
  const message: string = single.diagnostic.message;
  // @ts-expect-error The error arm cannot be used as a checked result.
  const resultWork: string = single.result.work_limit;
  void [message, resultWork];
}
const row = batch.rows[0];
if (row?.status === "checked") {
  const rowWork: string = row.result.work_limit;
  void rowWork;
} else if (row) {
  const rowMessage: string = row.diagnostic.message;
  void rowMessage;
}

// @ts-expect-error Required nullable differs from omitted.
const missingSource: Pick<Report, "source_sha256"> = {};
// @ts-expect-error JSON omission differs from a present undefined value.
const undefinedPinned: Pick<SelectionRequest, "pinned"> = {pinned: undefined};
// @ts-expect-error Work units retain exact decimal strings.
const workNumber: number = single.request.work_limit;
// @ts-expect-error Wire tags cannot widen to arbitrary statuses.
const invalidTag: Report["status"] = "complete";
void [reportIsAny, rowIsAny, singleTag, batchTag, work, source, pinned, missingSource,
  undefinedPinned, workNumber, invalidTag];

export async function checkLoadedValidator(value: unknown): Promise<void> {
  const validate = await loadCheckValidator("study-safety-batch-v1");
  if (validate(value)) {
    const tag: "study_safety_batch_v1" = value.kind;
    // @ts-expect-error A study result has no CLI report version field.
    void value.schema;
    void tag;
  }
  // @ts-expect-error A family must name a generated root.
  await loadCheckValidator("replay");
}

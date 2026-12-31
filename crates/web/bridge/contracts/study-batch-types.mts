import type {StudyBatchReport} from "./study-safety-batch-v1.js";

declare const report: StudyBatchReport;
const tag: "study_safety_batch_v1" = report.kind;
const work: string = report.work_limit_per_query;
const first = report.rows[0];
if (first.check.status === "checked") {
    const verdict: string = first.check.result.verdict;
    void verdict;
}
if (first.trace?.status === "encoded") {
    const artifact: string = first.trace.artifact;
    void artifact;
}
// @ts-expect-error The operation's work allowance is a canonical decimal string.
const impossibleWork: number = report.work_limit_per_query;
// @ts-expect-error Eight is the maximum length.
void report.rows[8];
// @ts-expect-error The root contract is closed.
void report.source_digest;
void [tag, work];

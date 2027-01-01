import type {OrdinaryCheckReply} from "./ordinary-check-reply.mjs";
import type {StudyBatchReply} from "./study-batch-reply.mjs";
import type {WireOperationMap} from "./wire-operation-map.mjs";

type Assert<T extends true> = T;
type RequestTags = {
  [Operation in keyof WireOperationMap]:
    [WireOperationMap[Operation]["request"]] extends [never] ? false : true;
}[keyof WireOperationMap];

export type EveryOperationHasARequest = Assert<RequestTags>;

export function wireOperationTypeChecks(
  bundle: WireOperationMap["resolve_bundle"],
  study: WireOperationMap["study_safety_batch"],
  check: WireOperationMap["check"],
): void {
  const bundleName: "resolve_bundle" = bundle.request.operation;
  const studyName: "study_safety_batch" = study.request.operation;
  const studyReply: StudyBatchReply = study.reply;
  const checkReply: OrdinaryCheckReply = check.reply;
  void bundleName;
  void studyName;
  void studyReply;
  void checkReply;
  // @ts-expect-error Bundle resolution cannot return a Describe reply.
  const wrongBundleReply: WireOperationMap["describe"]["reply"] = bundle.reply;
  // @ts-expect-error A study safety batch does not return an ordinary check.
  const wrongStudyReply: WireOperationMap["check"]["reply"] = study.reply;
  void wrongBundleReply;
  void wrongStudyReply;
}

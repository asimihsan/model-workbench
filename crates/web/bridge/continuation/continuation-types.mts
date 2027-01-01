import type {ContinuationRequest} from "./continuation-request.mjs";
import type {ContinuationReply} from "./continuation-reply.mjs";
import type {ContrastReply} from "./contrast-reply.mjs";

const valid: ContinuationRequest = {operation:"continuation",source:"m",scenario:"A",property:"P",
  trace:"{}",instance:"{}",through:0,command:{kind:"choices",limit:4},work_limit:"0"};
// @ts-expect-error Work allowances are decimal strings.
const numeric: ContinuationRequest = {...valid,work_limit:0};
// @ts-expect-error A check requires the complete selected step.
const missingStep: ContinuationRequest = {...valid,command:{kind:"check"}};
declare const contrast: Extract<ContrastReply,{ok:true}>;
// @ts-expect-error Contrast evidence is not a continuation reply.
const wrongFamily: ContinuationReply = contrast;

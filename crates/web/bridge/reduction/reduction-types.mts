import type {ReductionRequest} from "./reduction-request.mjs";
import type {ReductionPlanReply} from "./reduction-plan-reply.mjs";
import type {ReducedCheckReply} from "./reduced-check-reply.mjs";

const valid: ReductionRequest = {operation:"inspect_reduction",source:"m",
  request:{scenario:"A",property:"P",work_limit:"1",classes:[]}};
// @ts-expect-error Optional allowance rejects explicit null.
const nullAllowance: ReductionRequest = {...valid,request:{...valid.request,analysis_work_limit:null}};
// @ts-expect-error Work remains a decimal string.
const numeric: ReductionRequest = {...valid,request:{...valid.request,work_limit:1}};
declare const checked: Extract<ReducedCheckReply,{ok:true}>;
// @ts-expect-error A reduced check cannot answer a planning-only request.
const wrongFamily: ReductionPlanReply = checked;

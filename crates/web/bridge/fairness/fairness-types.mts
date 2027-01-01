import type {FairnessRequest} from "./fairness-request.mjs";
import type {FairnessComparisonReply} from "./fairness-comparison-reply.mjs";
import type {FairnessRelaxationReply} from "./fairness-relaxation-reply.mjs";

const valid: FairnessRequest = {operation:"compare_fairness",source:"m",
  scenarios:["A","B"],property:"P",coordinates:[[0],[1]],work_limit:"0"};
// @ts-expect-error Fairness work is a decimal string.
const numeric: FairnessRequest = {...valid,work_limit:0};
// @ts-expect-error Ordinals apply to relaxation only.
const misplaced: FairnessRequest = {...valid,evidence_row:0};
declare const relaxed: Extract<FairnessRelaxationReply,{ok:true}>;
// @ts-expect-error Relaxation evidence is not a scenario comparison reply.
const wrongFamily: FairnessComparisonReply = relaxed;

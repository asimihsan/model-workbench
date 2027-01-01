import type {ObservationRequest} from "./observation-request.mjs";
import type {InvariantCoverageReply} from "./invariant-coverage-reply.mjs";
import type {PendingCoverageReply} from "./pending-coverage-reply.mjs";
import type {PropertyInfluenceReply} from "./property-influence-reply.mjs";

const valid: ObservationRequest = {operation:"invariant_coverage",source:"m",scenario:"A",
  property:"P",work_limit:"1"};
// @ts-expect-error Observation work remains a decimal string.
const numeric: ObservationRequest = {...valid,work_limit:1};
// @ts-expect-error Observation replies always correspond to one property.
const missing: ObservationRequest = {operation:"inspect_property",source:"m",scenario:"A",work_limit:"1"};
declare const pending: Extract<PendingCoverageReply,{ok:true}>;
declare const property: Extract<PropertyInfluenceReply,{ok:true}>;
// @ts-expect-error A pending-action result cannot answer an invariant coverage request.
const wrongKind: InvariantCoverageReply = pending;
// @ts-expect-error Static influence evidence cannot answer a live coverage request.
const staticResult: PendingCoverageReply = property;

import type {ContrastRequest} from "./contrast-request.mjs";
import type {ContrastReply} from "./contrast-reply.mjs";
import type {ReplayReply} from "./replay-reply.mjs";

const valid: ContrastRequest = {operation:"contrast", mode:"fairness", source:"m",
  baseline:"A", alternative:"B", property:"P", work_limit:"0"};
// @ts-expect-error Contrast limits are decimal strings.
const numeric: ContrastRequest = {...valid,work_limit:0};
// @ts-expect-error Contrast always identifies an alternative scenario.
const incomplete: ContrastRequest = {operation:"contrast",mode:"behavior",source:"m",baseline:"A",property:"P"};
declare const replay: Extract<ReplayReply,{ok:true}>;
// @ts-expect-error Replay is not a contrast result.
const wrongFamily: ContrastReply = replay;

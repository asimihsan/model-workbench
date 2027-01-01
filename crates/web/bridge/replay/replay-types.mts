// Independent compile-time controls for the generated transport roots.
import type {ReplayRequest} from "./replay-request.mjs";
import type {ReplayReply} from "./replay-reply.mjs";
import type {ReplayDiagramReply} from "./replay-diagram-reply.mjs";

const replay: ReplayRequest = {operation:"replay",source:"m",trace:"t",work_limit:"0"};
const diagram: ReplayRequest = {operation:"replay_diagram",source:"m",trace:"t",detail:"full"};

// @ts-expect-error Work limits use canonical strings, including zero.
const numeric: ReplayRequest = {operation:"replay",source:"m",trace:"t",work_limit:0};
// @ts-expect-error Diagram detail is unavailable on ordinary replay.
const misplaced: ReplayRequest = {operation:"replay",source:"m",trace:"t",detail:"full"};
// @ts-expect-error Shortening always requires its own work limit.
const incomplete: ReplayRequest = {operation:"shorten_loop",source:"m",trace:"t"};

declare const drawing: Extract<ReplayDiagramReply,{ok:true}>;
// @ts-expect-error A successful diagram cannot serve as a replay witness.
const wrongFamily: ReplayReply = drawing;
void [replay,diagram,numeric,misplaced,incomplete,wrongFamily];

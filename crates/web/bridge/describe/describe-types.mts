import type {DescribeRequest} from "./describe-request.mjs";
import type {DescribeReply} from "./describe-reply.mjs";

const request: DescribeRequest = {operation: "describe", source: "model M {}"};
const reply: DescribeReply = {ok: true, report: {kind: "description", description: {model: "M", queries: []}}};

// @ts-expect-error A declaration operation has no solver option.
const wrongRequest: DescribeRequest = {...request, solver: "owned"};
// @ts-expect-error The declaration branch cannot carry a verified check.
const wrongReply: DescribeReply = {ok: true, report: {kind: "verified_check"}};

void [reply, wrongRequest, wrongReply];

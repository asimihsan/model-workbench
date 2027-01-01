import type {CheckRequest} from "./check-request.mjs";
import type {VerifiedCheckReply} from "./verified-check-reply.mjs";

const request: CheckRequest = {operation: "check_verified", source: "", scenario: "S", property: "P", solver: "auto"};

// @ts-expect-error Verified checks have no ordinary trace flag.
const wrongRequest: CheckRequest = {...request, include_trace: true};
// @ts-expect-error A verified check cannot return an ordinary report.
const wrongReply: VerifiedCheckReply = {ok: true, report: {kind: "check"}};

void [wrongRequest, wrongReply];

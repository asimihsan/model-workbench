import assert from "node:assert/strict";
import type {CheckRequest} from "@workbench/check-request";
import type {FairnessRequest} from "@workbench/fairness-request";

type VerifiedCheck = Extract<CheckRequest, {operation: "check_verified"}>;
type Relaxation = Extract<FairnessRequest, {operation: "relax_fairness"}>;
type Packet = {raw: string; presentation_sha256: string};

function record(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

// Two genuine violations with the same model, scenario, property and
// action labels. Only the assignment distinguishes the configurations.
export async function checkSelectedPin(
  session: {execute(text: string): string},
  receiptResult: (packet: Packet, request: Relaxation) => Promise<unknown>,
) {
  const source=`model Delivery {
    const mode: Bool
    var done: Bool
    init { not done }
    action finish() when not done { done := true }
    temporal Progress = always(true implies eventually(done))
    scenario Start {}
    scenario On extends Start { bind mode = true }
    scenario Off extends Start { bind mode = false }
    check Progress in Start
    check Progress in On
    check Progress in Off
  }`;
  function run(args: VerifiedCheck | Relaxation) {
    const frame: unknown = JSON.parse(session.execute(JSON.stringify(args)));
    assert(record(frame) && frame["ok"] === true && record(frame["report"]), "Expected a successful engine report");
    return frame["report"];
  }

  const work_limit="5000000",property="Progress";
  function request(scenario: VerifiedCheck["scenario"]): Relaxation {
    const checked = run({operation:"check_verified",source,scenario,property,options:{work_limit},solver:"auto"});
    const instance = checked["instance_artifact"];
    assert(typeof instance === "string", "Missing checked configuration");
    return {operation:"relax_fairness",source,scenario:"Start",property,work_limit,evidence_row:0,instance};
  }

  function pinnedReport(args: Relaxation) {
    const report = run(args);
    assert(record(report["selected_evidence"]), "Missing selected fairness evidence");
    const relaxation = report["relaxation"];
    assert(record(relaxation) && Array.isArray(relaxation["rows"]) && record(relaxation["instance"]),
      "Missing pinned fairness relaxation");
    return {...report,selected_evidence:report["selected_evidence"],relaxation};
  }

  const on=request("On"),off=request("Off");
  assert.notEqual(on.instance,off.instance);
  const first=pinnedReport(on),second=pinnedReport(off);
  const digest=async (text: string)=>Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",new TextEncoder().encode(text))),
    b=>b.toString(16).padStart(2,"0")).join("");
  async function check(report: typeof first) {
    const raw=JSON.stringify({ok:true,report});
    return receiptResult({raw,presentation_sha256:await digest(raw)},on);
  }
  const original = await check(first);
  assert(record(original) && original["status"] === "compared", "Rejected the original pin");
  const accepted=[];
  for(const swap of ["trace","configuration"]){
    const report=structuredClone(first);
    report.selected_evidence=second.selected_evidence;
    report.relaxation["rows"]=second.relaxation["rows"];
    if(swap==="configuration")report.relaxation["instance"]=second.relaxation["instance"];
    try{await check(report);accepted.push(swap);}catch{}
  }
  if(accepted.length)throw Error("Accepted opposite pin: "+accepted);
}

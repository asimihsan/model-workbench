// Two genuine violations with the same model, scenario, property and
// action labels. Only the assignment distinguishes the configurations.
export async function checkSelectedPin(session, receiptResult) {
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
  const run=args=>JSON.parse(session.execute(JSON.stringify(args))).report;
  const work_limit="5000000",property="Progress";
  const request=scenario=>({operation:"relax_fairness",source,scenario:"Start",property,work_limit,evidence_row:0,
    instance:run({operation:"check_verified",source,scenario,property,options:{work_limit},solver:"auto"}).instance_artifact});
  const on=request("On"),off=request("Off");
  const first=run(on),second=run(off);
  const digest=async text=>Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",new TextEncoder().encode(text))),
    b=>b.toString(16).padStart(2,"0")).join("");
  async function check(report) {
    const raw=JSON.stringify({ok:true,report});
    return receiptResult({raw,presentation_sha256:await digest(raw)},on);
  }
  if ((await check(first)).status!=="compared") throw Error("Rejected the original pin");
  const accepted=[];
  for(const swap of ["trace","configuration"]){
    const report=structuredClone(first);
    report.selected_evidence=second.selected_evidence;
    report.relaxation.rows=second.relaxation.rows;
    if(swap==="configuration")report.relaxation.instance=second.relaxation.instance;
    try{await check(report);accepted.push(swap);}catch{}
  }
  if(accepted.length)throw Error("Accepted opposite pin: "+accepted);
}

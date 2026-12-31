// The engine validates the full contract before issuing the worker receipt.
// Bind it to this call and recompute both completion flags before presenting it.
function units(value) {
  if (typeof value !== "string" || !/^(0|[1-9][0-9]{0,19})$/.test(value)) throw Error();
  return BigInt(value);
}

function checkRows(receipt) {
  if (!Array.isArray(receipt.rules) || !Array.isArray(receipt.rows) ||
      receipt.rules.length >= 64 || receipt.rows.length > 64) throw Error();
  const edits = [["baseline",undefined]];
  const labels = new Set(), sources = new Set(), traces = new Set();
  for (const {label,strength} of receipt.rules) {
    if (typeof label !== "string" || !label || labels.has(label)) throw Error();
    labels.add(label);
    if (strength === "strong") edits.push(["weaken",label]);
    else if (strength !== "weak") throw Error();
    edits.push(["drop",label]);
  }
  if (edits.length !== receipt.rows.length) throw Error();
  let amount = units(receipt.work_limit), checked = 0n, verified = 0n;
  let comparison = "complete", evidence = "complete";
  for (const [i,row] of receipt.rows.entries()) {
    const {ordinal,edit,assessment} = row;
    const work = units(row.work);
    if (assessment.status !== "checked" &&
        (Object.hasOwn(assessment,"result") || Object.hasOwn(assessment,"source_sha256") ||
         Object.hasOwn(assessment,"trigger_coverage"))) throw Error();
    if (ordinal !== i || edit.operation !== edits[i][0] || edit.label !== edits[i][1] || work > amount) throw Error();
    if (comparison === "partial" || amount === 0n) {
      if (assessment.status !== "unstarted" || work !== 0n) throw Error();
      comparison = "partial";
      continue;
    }
    checked += work;
    amount -= work;
    if (assessment.status === "failed") {
      comparison = "partial";
      continue;
    }
    if (assessment.status !== "checked" || !/^[0-9a-f]{64}$/.test(assessment.source_sha256) ||
        (i === 0) !== (assessment.source_sha256 === receipt.source_sha256)) throw Error();
    if (sources.has(assessment.source_sha256)) throw Error();
    sources.add(assessment.source_sha256);
    const {verdict,replay} = assessment.result;
    if ((verdict !== "cutoff" && !work) || (verdict !== "violation" && replay !== undefined)) throw Error();
    if (verdict === "cutoff") comparison = "partial";
    else if (verdict === "violation") {
      if (replay.status === "verified") {
        const cost = units(replay.verified_work);
        if (!cost || cost > amount || !/^[0-9a-f]{64}$/.test(replay.trace_sha256)) throw Error();
        if (traces.has(replay.trace_sha256)) throw Error();
        traces.add(replay.trace_sha256);
        amount -= cost;
        verified += cost;
      } else {
        if (replay.status !== (amount ? "failed" : "unstarted")) throw Error();
        evidence = "partial";
        amount = 0n;
      }
    } else if (verdict !== "holds") throw Error();
  }
  if (comparison !== receipt.comparison || evidence !== receipt.evidence ||
      units(receipt.remaining) !== amount || units(receipt.check_work) !== checked ||
      units(receipt.verified_replay_work) !== verified) throw Error();
  return comparison === "complete" && evidence === "complete" ? "compared" : "incomplete";
}

async function verifySelection(report, ordinal, digest, sameJson) {
  if (ordinal === undefined) {
    if (Object.hasOwn(report,"selected_evidence")) throw Error();
    return;
  }
  const selected = report.selected_evidence;
  if (selected.ordinal !== ordinal || Object.keys(selected).length !== 2) throw Error();
  const row = report.relaxation.rows[ordinal];
  const assessment = row?.assessment;
  const result = assessment?.result;
  const artifact = selected.artifact;
  let expected;
  if (!row) expected = "missing_row";
  else if (assessment.status !== "checked" || result.verdict === "cutoff") expected = "unresolved";
  else if (result.verdict === "holds") expected = "no_violation";
  else if (result.replay.status !== "verified") expected = "replay_unavailable";
  else if (artifact.status === "size_limit") expected = "size_limit";
  else {
    const {source,trace} = artifact;
    if (artifact.status !== "pair" || Object.keys(artifact).length !== 3 ||
        typeof source !== "string" || !source || typeof trace !== "string" || !trace ||
        /[\uD800-\uDFFF]/u.test(source) || /[\uD800-\uDFFF]/u.test(trace) ||
        await digest(source) !== assessment.source_sha256 ||
        await digest(trace) !== result.replay.trace_sha256) throw Error();
    const {payload} = JSON.parse(trace);
    if (payload.source_sha256 !== assessment.source_sha256 ||
        payload.scenario !== report.relaxation.scenario ||
        payload.property !== report.relaxation.property ||
        !Array.isArray(payload.bindings) ||
        !sameJson(payload.bindings,report.relaxation.instance.bindings)) throw Error();
    return;
  }
  if (artifact.status !== expected || Object.keys(artifact).length !== 1) throw Error();
}

export async function relaxationResult(report, request, digest, sameJson) {
  const receipt = report.relaxation;
  const pin = request.instance === undefined ? null : await digest(request.instance);
  if (report.kind !== "fairness_relaxation_v1" ||
      receipt.schema !== "model-workbench/fairness-relaxation/v1" ||
      receipt.source_sha256 !== await digest(request.source) || receipt.pin_sha256 !== pin ||
      receipt.scenario !== request.scenario || receipt.property !== request.property ||
      receipt.work_limit !== request.work_limit || receipt.inspection_limit !== "5000000" ||
      units(receipt.inspection_work) > 5000000n || receipt.combinations_tested !== false) throw Error();
  if (request.instance !== undefined) {
    const supplied = JSON.parse(request.instance).payload;
    if (supplied.source_sha256 !== receipt.source_sha256 ||
        !sameJson(supplied.instance,receipt.instance)) throw Error();
  }
  const result = {status:checkRows(receipt),report,source_sha256:receipt.source_sha256};
  await verifySelection(report,request.evidence_row,digest,sameJson);
  return new TextEncoder().encode(JSON.stringify(result)).length <= 65536 ? result : {status:"output_limit"};
}

import { executeTool } from "../../workbench/webmcp.js";
import { lessonResult, replayLesson } from "./lesson-evidence.js";
import { workspaceSourceDigest } from "./rollback-workspace.js";

const original = "b7c6641164067d30d2fbf6be44260c6879e40a1842f19e0c08b4c3c9fc893785";
const late = "4e9e89d975645f3f71823cb359f2ff7a8aa19ba7458111baa0372fe3733c31a2";
const lab = document.querySelector("#garden-lab");
const run = lab.querySelector("#garden-run");
const cutoff = lab.querySelector("#garden-cutoff");
const stop = lab.querySelector("#garden-stop");
const status = lab.querySelector("[role=status]");
const detail = lab.querySelector("#garden-detail");
const summary = detail => document.dispatchEvent(new CustomEvent("guided-summary",{detail}));
let active;

async function model(name, identity, signal) {
  const link = document.querySelector('a[download][href$="/'+name+'"]');
  const url = new URL(link.href);
  if (url.origin !== location.origin) throw Error();
  const response = await fetch(url,{signal,credentials:"omit",redirect:"error"});
  if (!response.ok) throw Error();
  const source = await response.text();
  if (await workspaceSourceDigest(source) !== identity) throw Error();
  return source;
}

async function investigate(source, identity, scenario, work_limit, signal) {
  const request = {source,scenario,property:"BedIsWatered",work_limit};
  const coverage = await executeTool("pending_coverage",request,signal);
  const {report} = coverage;
  if (coverage.source_sha256 !== identity || report.source_sha256 !== identity ||
      report.kind !== "pending_coverage_v1" || report.work_limit !== work_limit ||
      report.scenario !== scenario || report.property !== request.property) throw Error();
  // For these pinned sources each action can fire at most once per path.
  // Check the observed transition counts separately from the verdict.
  const enabled = scenario === "HailWithShed";
  const fails = enabled && identity === original;
  const empty = work_limit === "0";
  const expected = [
    ["hailFalls",fails ? "3" : enabled ? "1" : "0",fails ? "2" : "0","0"],
    ["fetchTools",fails ? "2" : "1",fails ? "2" : "1","0"],
    ["water","1","1","1"]
  ];
  if (!Array.isArray(report.rows) || report.rows.length !== expected.length) throw Error();
  for (const [action,named,pending,discharging] of expected) {
    const rows = report.rows.filter(row=>row.action === action);
    if (rows.length !== 1 || rows[0].named !== (empty ? "0" : named) ||
        rows[0].pending !== (empty ? "0" : pending) ||
        rows[0].discharging !== (empty ? "0" : discharging)) throw Error();
  }
  if (empty) {
    if (coverage.status !== "cutoff" || report.verdict !== "cutoff" || report.states !== "0" ||
        report.work !== "0" || report.exhaustive !== false) throw Error();
    return "Late hail · cutoff at zero work. No states examined. Hail while dry remains unresolved.";
  }
  const check = await executeTool("check_verified",{...request,solver:"auto"},signal);
  const result = lessonResult(check,request,identity);
  const hail = report.rows.find(row=>row.action === "hailFalls");
  const bindings = result.selection.bindings;
  const bound = (name,value) => bindings.some(b=>b.name === name &&
    b.value.kind === "bool" && b.value.value === value);
  if (coverage.status !== "checked" || result.selection.model !== "Garden" ||
      !Array.isArray(bindings) || bindings.length !== 2 ||
      !bound("hasShed",true) || !bound("hailPossible",enabled) ||
      result.verdict !== report.verdict || result.verdict !== (fails ? "violation" : "holds") ||
      result.judgement !== "met" || report.exhaustive !== !fails ||
      report.states !== (fails ? "6" : enabled ? "4" : "3") ||
      typeof report.work !== "string" || !/^[1-9][0-9]{0,5}$/.test(report.work) ||
      Number(report.work) < report.rows.reduce((sum,row)=>sum+Number(row.named),0) ||
      Number(report.work) > Number(work_limit)) throw Error();
  if (!fails) {
    return enabled ? "Late hail · holds. One hail transition, none while dry. Watering had already finished."
      : "Hail disabled · holds. No hail transitions anywhere in the complete search.";
  }
  const {steps} = await replayLesson(source,check.report,signal);
  const actions = steps.map(step=>step.action);
  if (actions.join(",") !== "hailFalls,fetchTools,@stutter" ||
      !steps.every(step=>step.destination.find(field=>field.name==="watered")?.value.value === false)) throw Error();
  return "Hail at any time · violation. Observed "+hail.pending+" of "+hail.named+
    " hail transitions while dry. Replayed "+actions.slice(0,2).join(" → ")+" → repeat the dry state forever.";
}

function reset() {
  active?.controller.abort();
  active = undefined;
  detail.hidden = stop.hidden = true;
  detail.replaceChildren();
  run.disabled = cutoff.disabled = false;
  status.textContent = "";
  summary("");
}

async function start(button) {
  reset();
  const controller = new AbortController();
  const signal = AbortSignal.any([controller.signal,AbortSignal.timeout(30000)]);
  active = {controller,button};
  stop.hidden = false;
  stop.focus({preventScroll:true});
  run.disabled = cutoff.disabled = true;
  status.textContent = "Checking when hail can fall…";
  try {
    const lines = [];
    if (button === run) {
      const source = await model("garden.model",original,signal);
      for (const scenario of ["Shed","HailWithShed"])
        lines.push(await investigate(source,original,scenario,"100000",signal));
    }
    const changed = await model("late-hail.model",late,signal);
    lines.push(await investigate(changed,late,"HailWithShed",button === run ? "100000" : "0",signal));
    signal.throwIfAborted();
    const list = document.createElement("ul");
    for (const line of lines) {
      const item = document.createElement("li");
      item.textContent = line;
      list.append(item);
    }
    detail.append(list);
    detail.hidden = false;
    status.textContent = button === run ? "Three timings checked. One failure replayed." : "Search stopped at the work limit.";
    summary("\n## Garden · BedIsWatered\n\n"+lines.map(line=>"- "+line).join("\n")+"\n");
    if (document.activeElement === stop) detail.focus();
  } catch {
    if (active?.controller === controller) status.textContent = "Could not verify the exercise. Reload or use the command-line guide.";
  } finally {
    if (active?.controller === controller) {
      run.disabled = cutoff.disabled = false;
      if (document.activeElement === stop) button.focus();
      stop.hidden = true;
      active = undefined;
    }
  }
}
run.onclick = () => start(run);
cutoff.onclick = () => start(cutoff);
stop.onclick = () => {
  const button = active.button;
  reset();
  status.textContent = "Cancelled.";
  button.focus();
};
window.addEventListener("pagehide",reset);
lab.hidden = false;

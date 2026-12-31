import {executeTool} from "../../workbench/webmcp.js";
import {workspaceSourceDigest as digest} from "./rollback-workspace.js";
import {lessonResult,replayLesson} from "./lesson-evidence.js";

const lab = document.querySelector("#print-lab");
const run = lab.querySelector("#print-run");
const cancel = lab.querySelector("#print-stop");
const detail = lab.querySelector("#print-detail");
const status = lab.querySelector("[role=status]");
const summary = detail => document.dispatchEvent(new CustomEvent("guided-summary",{detail}));
const identity = "3b0d9ccbbcc3af3c1abb79c81108350eb8a47a20532323a342f753fae7db86f3";
const selection = {scenario:"RoutineInspection",property:"AllOrdersPrinted",work_limit:"5000000"};
const questions = [
  ["Baseline", null, "All three rules apply."],
  ["Warmup", ["orderPoster","@stutter"], "The printer can stay cold forever. Neither hearing a bell nor inspecting the ledger is enabled while it warms up."],
  ["BellHandling", null, "Inspection still finds unread orders even if the printer never responds to a bell."],
  ["LedgerInspection", ["orderPoster","finishWarmup","missBell","@stutter"], "The bell disappears before the printer handles it. Weak fairness allows that. The ledger still contains the order, but nobody has to inspect it."]
];
let active;

async function investigate(signal) {
  const response = await fetch(new URL("../../examples/print-shop/print_shop.model",import.meta.url),
    {signal,credentials:"omit",redirect:"error"});
  if (!response.ok) throw Error();
  const source = await response.text();
  if (await digest(source) !== identity) throw Error();
  const answer = await executeTool("relax_fairness",{source,...selection},signal);
  const report = answer.report.relaxation;
  if (answer.status !== "compared" || report.rows.length !== questions.length ||
      report.unlabeled_untested !== 0 || report.source_sha256 !== identity) throw Error();
  const lines = [];
  for (const [i,[name,expected,why]] of questions.entries()) {
    const {edit,assessment} = report.rows[i];
    if (i ? edit.operation !== "drop" || edit.label !== name || edit.unchanged_grounded_obligations !== false
          : edit.operation !== "baseline") throw Error();
    // Rebuild the edit from this lesson's one-line directive. Compare its
    // identity before checking and replaying the paired trace independently.
    const edited = i ? source.replace(new RegExp("assume "+name+":.*")," ") : source;
    const hash = await digest(edited);
    if (assessment.source_sha256 !== hash || assessment.result.verdict !== (expected ? "violation" : "holds")) throw Error();
    let line = (i ? "Drop "+name : name)+" · "+assessment.result.verdict+". ";
    if (expected) {
      const check = await executeTool("check_verified",{source:edited,...selection,solver:"auto"},signal);
      const result = lessonResult(check,selection,hash);
      const receipt = assessment.result.replay;
      if (result.verdict !== "violation" || receipt.status !== "verified" ||
          typeof receipt.verified_work !== "string" ||
          result.evidence.lasso?.loop_start !== expected.length-1 ||
          await digest(check.report.trace) !== receipt.trace_sha256) throw Error();
      const {steps} = await replayLesson(edited,check.report,signal,receipt.verified_work);
      const names = steps.map(step=>step.action);
      if (names.join(",") !== expected.join(",")) throw Error();
      line += "Replayed "+names.map(n=>n==="@stutter" ? "repeat this state forever" : n).join(" → ")+". ";
    }
    lines.push(line+why);
  }
  return lines;
}

function reset() {
  active?.abort();
  active = undefined;
  detail.replaceChildren();
  detail.hidden = cancel.hidden = true;
  run.disabled = false;
  status.textContent = "";
  summary("");
}
run.onclick = async () => {
  reset();
  const controller = active = new AbortController();
  const signal = AbortSignal.any([controller.signal,AbortSignal.timeout(30000)]);
  cancel.hidden = false;
  cancel.focus({preventScroll:true});
  run.disabled = true;
  status.textContent = "Checking the baseline and three independent changes…";
  try {
    const lines = await investigate(signal);
    signal.throwIfAborted();
    for (const line of lines) {
      const item = document.createElement("li");
      item.textContent = line;
      detail.append(item);
    }
    detail.hidden = false;
    status.textContent = "Four checks complete. Two failures replayed.";
    summary("\n## Print Shop · AllOrdersPrinted in RoutineInspection\n\n"+
      lines.map(line=>"- "+line).join("\n")+"\n\nEach edit starts from the baseline. Combinations remain untested.\n");
    if (document.activeElement === cancel) detail.focus();
  } catch {
    if (controller === active) status.textContent = "Could not verify the complete exercise. Reload or use the commands below.";
  } finally {
    if (controller === active) {
      run.disabled = false;
      if (document.activeElement === cancel) run.focus();
      cancel.hidden = true;
      active = undefined;
    }
  }
};
cancel.onclick = () => { reset(); status.textContent = "Cancelled."; run.focus(); };
window.addEventListener("pagehide",reset);
lab.hidden = false;

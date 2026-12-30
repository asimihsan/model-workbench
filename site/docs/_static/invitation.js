import { replayMatches } from "../../workbench/tool-evidence.js";
import { executeTool } from "../../workbench/webmcp.js";
import { workspaceSourceDigest as digest } from "./rollback-workspace.js";

const identity = "b9a391cbfc4621e1eba4a51d706381cd03c05638bfbe2ecbb213db68c5b9bc6e";
const work_limit = "500000";
const lab = document.querySelector("#invitation-lab");
const detail = lab.querySelector("#invitation-detail");
const run = lab.querySelector("#invitation-run");
const stop = lab.querySelector("#invitation-stop");
const status = lab.querySelector("[role=status]");
const summary = detail => document.dispatchEvent(new CustomEvent("guided-summary",{detail}));
let active;

// Require both the weak control and the positive replacement test. A safe
// policy that blocks every replacement cannot answer the second question.
const strict = "OnlyPresentedPending", weak = "SomeInvitationWasPending";
const fresh = "FreshApprovalAfterRevocation";
const questions = [
  ["Exact",strict,"holds"], ["AccountMatch",strict,"violation"],
  ["AccountBlock",strict,"holds"], ["AccountMatch",weak,"holds"],
  ["NoPendingCheck",weak,"violation"], ["Exact",fresh,"found"],
  ["AccountMatch",fresh,"found"], ["AccountBlock",fresh,"unreachable"]
];

const policy = {Exact:"SameIdentity", AccountMatch:"AnyPending",
  AccountBlock:"BlockAfterRevocation", NoPendingCheck:"NoPendingRequired"};

function matches(selection,scenario,property) {
  const [binding] = selection.bindings;
  return selection.model === "InvitationReissue" && selection.scenario === scenario &&
    selection.property === property && selection.bindings.length === 1 && binding.name === "policy" &&
    binding.value.kind === "atom" && binding.value.value.sort === "Policy" &&
    binding.value.value.name === policy[scenario];
}

async function compare(signal) {
  const response = await fetch(new URL("../../workbench/examples/invitation-reissue.model",import.meta.url),
    {signal,credentials:"omit",redirect:"error"});
  if (!response.ok) throw Error();
  const source = await response.text();
  if (await digest(source) !== identity) throw Error();
  const batch = await executeTool("check_all",{source,solver:"auto",work_limit},signal);
  if (batch.status !== "checked" || batch.solver !== "auto" || batch.work_limit !== work_limit ||
       batch.source_sha256 !== identity || batch.rows.length !== questions.length)
    throw Error();
  const lines = [];
  for (const [index,[scenario,property,verdict]] of questions.entries()) {
    const {query,status,report:{result,trace}} = batch.rows[index];
    const work = result.evidence.stats.work;
    if (status !== "checked" || query.scenario !== scenario || query.property !== property ||
        !matches(result.selection,scenario,property) || result.source_sha256 !== identity ||
        typeof work !== "string" || !/^(0|[1-9][0-9]*)$/.test(work) || BigInt(work) > BigInt(work_limit) ||
        result.solver.requested !== "auto" || result.solver.selected !== "exhaustive" ||
        result.work_limit !== work_limit || result.verdict !== verdict || result.judgement !== "met") throw Error();
    let line = scenario+" · "+property+" · "+verdict;
    if (verdict === "found" || verdict === "violation") {
      const replay = await executeTool("replay",{source,trace,work_limit},signal);
      if (replay.status !== "valid_replay" || replay.source_sha256 !== identity ||
          replay.work_limit !== work_limit || !matches(replay.report.selection,scenario,property) ||
          !replayMatches(replay.report,trace,identity,await digest(trace),work_limit) ||
          JSON.stringify(replay.report.witness) !== JSON.stringify(result.evidence.witness)) throw Error();
      const steps = replay.report.witness.steps;
      const last = steps.at(-1);
      const tokens = state => ["oldToken","newToken"].map(name=>
        state.find(field=>field.name===name).value.value.name);
      const before = tokens(steps.at(-2).destination);
      const after = tokens(last.destination);
      line += " · State "+(steps.length-1)+" → "+steps.length+" · "+last.action+"() · old "+
        before[0]+" → "+after[0]+" · new "+before[1]+" → "+after[1];
    }
    lines.push(line);
  }
  return lines;
}

function reset() {
  active?.abort();
  active = undefined;
  detail.hidden = stop.hidden = true;
  run.disabled = false;
  detail.replaceChildren();
  status.textContent = "";
  summary("");
}

run.onclick = async () => {
  reset();
  const controller = active = new AbortController();
  stop.hidden = false;
  stop.focus({preventScroll:true});
  run.disabled = true;
  status.textContent = "Checking eight claims and replaying four traces…";
  try {
    const lines = await compare(AbortSignal.any([controller.signal,AbortSignal.timeout(30000)]));
    if (active !== controller) return;
    const copy = [];
    for (const [title,indices] of [
      ["Which invitation was pending?",[3,1,4]],
      ["Can the replacement still work?",[2,7,0,5,6]]
    ]) {
      const heading = document.createElement("strong");
      heading.textContent = title;
      const list = document.createElement("ul");
      copy.push("### "+title+"\n");
      for (const index of indices) {
        const item = document.createElement("li");
        item.textContent = lines[index];
        list.append(item);
        copy.push("- "+lines[index]);
      }
      detail.append(heading,list);
      copy.push("");
    }
    detail.hidden = false;
    status.textContent = "Eight checks complete. Four traces replayed.";
    summary("\n## Invitation reissue · 500,000 work units per check\n\n"+copy.join("\n"));
    if (document.activeElement === stop) detail.focus();
  } catch {
    if (active === controller) status.textContent = "Unresolved. Try again or step through the model below.";
  } finally {
    if (active === controller) {
      run.disabled = false;
      if (document.activeElement === stop) run.focus();
      stop.hidden = true;
      active = undefined;
    }
  }
};
stop.onclick = () => {reset(); status.textContent = "Cancelled."; run.focus();};
window.addEventListener("pagehide",reset);
lab.hidden = false;

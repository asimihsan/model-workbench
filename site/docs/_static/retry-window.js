import { executeTool } from "../../workbench/webmcp.js";
import { workspaceSourceDigest } from "./rollback-workspace.js";
import { lessonResult, replayLesson } from "./lesson-evidence.js";

const identity = "39dbe9abebfc4ac8ffc8d6298ebf8913dc951f9b0c4878364f4f70bf32de14cb";
const work_limit = "500000";
const lab = document.querySelector("#retry-lab");
const run = lab.querySelector("#retry-run");
const stop = lab.querySelector("#retry-stop");
const status = lab.querySelector("[role=status]");
const detail = lab.querySelector("#retry-result");
const back = lab.querySelector("#retry-back");
const next = lab.querySelector("#retry-next");
const summary = detail => document.dispatchEvent(new CustomEvent("guided-summary", {detail}));
let active;

// Keep every frame tied to the replayed request, including the first
// two submissions. The queue is still empty before the first action.
function frames({initial, steps}) {
  function pending(state) {
    const [{name,value}] = state;
    if (state.length !== 1 || name !== "pending" || value.kind !== "seq") throw Error();
    return value.value.map(request);
  }
  function request(atom) {
    if (atom.kind !== "atom" || atom.value.sort !== "Request" ||
        !["A","B","C","D"].includes(atom.value.name)) throw Error();
    return atom.value.name;
  }
  const rows = [{action:"Initial state",queue:pending(initial)}];
  if (steps.length !== 3 || rows[0].queue.length) throw Error();
  for (const [i,step] of steps.entries()) {
    const arg = step.arguments[0];
    const id = request(arg.value);
    const queue = pending(step.destination);
    const prior = rows[i].queue;
    if (step.arguments.length !== 1 || arg.name !== "r" ||
        step.action !== (i === 2 ? "timeout" : "submit") ||
        (i === 2 ? id !== prior[0] : prior.includes(id)) ||
        queue.join() !== [...prior,id].join()) throw Error();
    rows.push({action:step.action+"("+id+")",queue});
  }
  return rows;
}

async function investigate(signal) {
  const url = document.querySelector('a[download][href$="/retry_window.model"]').href;
  if (new URL(url).origin !== location.origin) throw Error();
  const response = await fetch(url,{signal,redirect:"error",credentials:"omit"});
  if (!response.ok) throw Error();
  const source = await response.text();
  if (await workspaceSourceDigest(source) !== identity) throw Error();
  const batch = await executeTool("check_all",{source,solver:"auto",work_limit},signal);
  const questions = [
    ["Requeue","NoEqualPair","holds"],
    ["Requeue","OnePendingCopy","violation"],
    ["KeepPosition","OnePendingCopy","holds"],
    ["Requeue","FrontIsPending","holds"],
    ["Requeue","AppendFits","holds"]
  ];
  if (batch.status !== "checked" || batch.solver !== "auto" || batch.work_limit !== work_limit ||
      batch.source_sha256 !== identity || batch.rows.length !== questions.length) throw Error();
  const checks = questions.map(([scenario,property,verdict],i)=>{
    const row = batch.rows[i];
    const result = lessonResult(row,{scenario,property,work_limit},identity);
    const {model,bindings,scope} = result.selection;
    const [binding] = bindings;
    if (model !== "RetryWindow" || scope.Request.join() !== "A,B,C,D" ||
        bindings.length !== 1 || binding.name !== "retryInPlace" ||
        binding.value.kind !== "bool" || binding.value.value !== (scenario === "KeepPosition") ||
        row.query.scenario !== scenario || row.query.property !== property ||
        result.verdict !== verdict || result.judgement !== "met") throw Error();
    return scenario+" · "+property+" · "+verdict;
  });
  return {checks,rows:frames(await replayLesson(source,batch.rows[1].report,signal))};
}

function reset() {
  active?.abort();
  active = undefined;
  detail.hidden = stop.hidden = true;
  status.textContent = "";
  detail.querySelector("ul").replaceChildren();
  next.onclick = back.onclick = null;
  run.disabled = false;
  summary("");
}

function show({checks,rows}) {
  let index = 0;
  const heading = detail.querySelector("p");
  heading.textContent = "Requeue passes the pair check but breaks the one-copy rule. KeepPosition passes the one-copy check.";
  detail.querySelector("ul").replaceChildren(...checks.map(line=>{
    const item = document.createElement("li");
    item.textContent = line;
    return item;
  }));
  function move(delta) {
    index += delta;
    const {action,queue} = rows[index];
    detail.querySelector("#retry-step").textContent = "Step "+index+" of 3 · "+action+
      (index ? " · Front first" : " · Empty queue");
    detail.querySelector("ol").replaceChildren(...queue.map(id=>{
      const li = document.createElement("li");
      const label = document.createElement(queue.indexOf(id) !== queue.lastIndexOf(id) ? "strong" : "span");
      label.textContent = "Request "+id;
      li.append(label);
      return li;
    }));
    detail.querySelector("#retry-finding").textContent = index === 3
      ? "Positions 1 and 3 both contain "+queue[0]+". Removing the first copy leaves another."
      : "No duplicate yet.";
    back.disabled = index === 0;
    next.disabled = index === 3;
    if (delta && (back.disabled || next.disabled)) (next.disabled ? back : next).focus({preventScroll:true});
  }
  back.onclick = ()=>move(-1);
  next.onclick = ()=>move(1);
  move(0);
  detail.hidden = false;
  status.textContent = "Five checks completed. Three steps replayed.";
  if (document.activeElement === stop) heading.focus();
  summary(["","## Retry Window results", "",
    "Model RetryWindow · four requests, three slots · work limit "+work_limit+" per check",
    "","Source SHA-256 "+identity,"",
    "Retrying in place preserves queue uniqueness in this scope. Completion and external effects are separate questions.",
    "", ...checks.map(line=>"- "+line),"",
    "### Replayed violation · Requeue · OnePendingCopy","",
    ...rows.map(({action,queue},i)=>"    "+i+". "+action+" → ["+queue.join(", ")+"]"),""].join("\n"));
}

run.onclick = async () => {
  reset();
  const controller = active = new AbortController();
  run.disabled = true;
  stop.hidden = false;
  stop.focus({preventScroll:true});
  status.textContent = "Checking the queue and replaying the failure…";
  try {
    const result = await investigate(AbortSignal.any([controller.signal,AbortSignal.timeout(30000)]));
    if (controller === active) show(result);
  } catch {
    if (controller === active) {
      const restore = document.activeElement === stop;
      reset();
      status.textContent = "Could not verify the exercise. Try again or use the CLI below.";
      if (restore) run.focus({preventScroll:true});
    }
  } finally {
    if (controller === active) {
      active = undefined;
      run.disabled = false;
      stop.hidden = true;
    }
  }
};
stop.onclick = () => {
  reset();
  status.textContent = "Cancelled.";
  run.focus({preventScroll:true});
};
window.addEventListener("pagehide",reset);
lab.hidden = false;

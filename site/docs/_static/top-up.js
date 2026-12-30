import { executeTool } from "../../workbench/webmcp.js";

const lab = document.querySelector("#fare-lab");
const starter = document.querySelector(".fare-starter pre").textContent;
const source = lab.querySelector("textarea");
const property = lab.querySelector("#fare-query");
const limit = lab.querySelector("#fare-limit");
const status = lab.querySelector("[role=status]");
const output = lab.querySelector("pre");
const check = lab.querySelector("#fare-check");
const stop = lab.querySelector("#fare-stop");
const summary = detail => document.dispatchEvent(new CustomEvent("guided-summary", {detail}));
let active;

function clear(message) {
  active?.abort();
  active = undefined;
  check.removeAttribute("aria-disabled");
  stop.hidden = output.hidden = true;
  output.textContent = "";
  status.textContent = message;
  summary("");
}

function restore() {
  clear("Ready to check the starter.");
  source.value = starter;
  property.value = "OneFare";
  limit.checked = false;
}

function state(fields) {
  return fields.map(({name,value}) => name + " = " +
    (value.kind === "atom" ? value.value.name : JSON.stringify(value.value))).join(", ");
}

async function investigate(request, signal) {
  const response = await executeTool("check_verified", request, signal);
  if (response.status === "cutoff") return {message:"Work limit reached. The result is inconclusive."};
  if (response.status === "diagnostic") return {message:"Could not check this model. " + response.message};
  if (response.status !== "checked") throw Error();
  const {result, trace} = response.report;
  const message = request.property + " · " + result.verdict + " · " + result.evidence.stats.work + " work units";
  if (["holds","unreachable"].includes(result.verdict)) return {message};
  if (!["violation","found"].includes(result.verdict) || !trace) throw Error();
  const replay = await executeTool("replay", {source:request.source,trace,work_limit:request.work_limit},signal);
  if (replay.status !== "valid_replay" ||
      JSON.stringify(replay.report.witness) !== JSON.stringify(result.evidence.witness)) throw Error();
  const {initial,steps} = replay.report.witness;
  const rows = ["Start · " + state(initial), ...steps.map((step,i) =>
    (i+1) + ". " + step.action + " · " + state(step.destination))];
  return {message:message+" · Replay verified", trace:rows.join("\n")};
}

lab.oninput = () => clear("Check again to see results for these inputs.");
lab.querySelector("#fare-reset").onclick = restore;
stop.onclick = () => { clear("Stopped. No conclusion."); check.focus(); };
check.onclick = async () => {
  if (active) return;
  check.focus({preventScroll:true});
  clear("Checking in this browser…");
  const controller = active = new AbortController();
  check.setAttribute("aria-disabled","true");
  stop.hidden = false;
  const request = {source:source.value,scenario:"Kiosk",property:property.value.trim(),
    solver:"auto",work_limit:limit.checked ? "1" : "5000000"};
  try {
    const result = await investigate(request, controller.signal);
    if (active !== controller) return;
    status.textContent = result.message;
    if (result.trace) {
      output.textContent = result.trace;
      output.hidden = false;
    }
    if (request.source === starter && ["OneFare","Paid"].includes(request.property) &&
        result.message.startsWith(request.property + " · ")) {
      summary("\n## Starter result in Kiosk\n\n" + result.message + "\n");
    }
  } catch {
    if (active === controller) status.textContent = "Could not verify this result. Retry or use the CLI below.";
  } finally {
    if (active === controller) {
      active = undefined;
      check.removeAttribute("aria-disabled");
      if (document.activeElement === stop) check.focus();
      stop.hidden = true;
    }
  }
};
restore();
lab.hidden = false;

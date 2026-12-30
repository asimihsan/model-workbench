import { lessonResult, replayLesson } from "./lesson-evidence.js";
import { executeTool } from "../../workbench/webmcp.js";
import { workspaceSourceDigest as digest } from "./rollback-workspace.js";

const lab = document.querySelector("#bundle-lab");
const detail = lab.querySelector("#bundle-detail");
const status = lab.querySelector("[role=status]");
const stop = lab.querySelector("#bundle-stop");
const buttons = lab.querySelectorAll("[data-entry]");
const summary = detail => document.dispatchEvent(new CustomEvent("guided-summary",{detail}));
const original = "40d339964c1a42e660474ba2aabc0ed79da4cb677ef76be9cc0a008cdd71b646";
const work_limit = "5000000";
let active;

async function investigate(entry, signal) {
  const property = entry === "deployment" ? "StaysAtV1" : "StaysAtV2";
  const response = await fetch(new URL("../../examples/rollback/releases.bundle.json",import.meta.url),
    {signal,credentials:"omit",redirect:"error"});
  if (!response.ok) throw Error();
  const manifest = await response.text();
  if (await digest(manifest) !== original) throw Error();

  async function resolve(bundle) {
    const result = await executeTool("resolve_bundle",{entry,bundle},signal);
    if (result.status !== "resolved" || result.entry !== entry || result.bundle_sha256 !== await digest(bundle)
        || result.source_sha256 !== await digest(result.report.source)) throw Error();
    return result.report.source;
  }
  async function check(source) {
    const request = {source,scenario:"Small",property,solver:"auto",work_limit};
    const check = await executeTool("check_verified",request,signal);
    const identity = await digest(source);
    const result = lessonResult(check,request,identity);
    if (check.source_sha256 !== identity || result.verdict !== "violation") throw Error();
    const {trace} = check.report;
    const {initial,steps} = await replayLesson(source,check.report,signal);
    if (steps.length !== 1) throw Error();
    const [step] = steps;
    const running = state => state.find(field=>field.name === "running").value.value.name;
    const change = step.action + "() changes " + running(initial) + " → " + running(step.destination);
    return {trace,change};
  }

  const before = await check(await resolve(manifest));
  const source = await resolve(manifest.replace("V1, V2","V1, V2, V3"));
  const stale = await executeTool("replay",{source,trace:before.trace,work_limit},signal);
  if (stale.source_sha256 !== await digest(source) || stale.status !== "diagnostic" || stale.kind !== "invalid_replay" ||
      stale.message !== "trace source digest does not match this model") throw Error();
  const after = await check(source);
  if (before.change !== after.change) throw Error();
  return [
    "V1 and V2 · " + property + " fails. Replay confirms " + before.change + ".",
    "Add V3 · The old trace was rejected because its source digest differs.",
    "Check again · A fresh trace confirms " + after.change + "."
  ];
}

function reset() {
  active?.abort();
  active = undefined;
  stop.hidden = detail.hidden = true;
  detail.replaceChildren();
  summary("");
  for (const button of buttons) button.setAttribute("aria-pressed","false");
}

for (const button of buttons) button.onclick = async () => {
  button.focus({preventScroll:true});
  reset();
  const controller = active = new AbortController();
  button.setAttribute("aria-pressed","true");
  stop.hidden = false;
  status.textContent = "Checking both versions…";
  try {
    const rows = await investigate(button.dataset.entry,AbortSignal.any([controller.signal, AbortSignal.timeout(30000)]));
    if (controller !== active) return;
    const list = document.createElement("ol");
    for (const text of rows) {
      const item = document.createElement("li");
      item.textContent = text;
      list.append(item);
    }
    const title = document.createElement("strong");
    title.textContent = "The old trace belongs to the original model. The failure still occurs.";
    detail.append(title,list);
    detail.hidden = false;
    status.textContent = "Two new traces verified.";
    summary("\n## Shared release exercise · " + button.dataset.entry + " in Small\n\n" +
      rows.map(text=>"- "+text).join("\n")+"\n");
    if (document.activeElement === button || document.activeElement === stop) detail.focus();
  } catch {
    if (controller === active) status.textContent = "Unresolved. Try again or follow the CLI steps below.";
  } finally {
    if (controller === active) {
      if (document.activeElement === stop) button.focus();
      stop.hidden = true;
      active = undefined;
    }
  }
};
stop.onclick = () => {
  const button = lab.querySelector("[aria-pressed=true]");
  reset();
  status.textContent = "Cancelled.";
  button?.focus();
};
window.addEventListener("pagehide",()=>{reset();status.textContent="";});
lab.hidden = false;

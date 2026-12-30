// Recompute the three public recording checks. Never read a saved answer.
import { executeTool } from "../../workbench/webmcp.js";
import { workspaceSourceDigest as digest } from "./rollback-workspace.js";

const lab = document.querySelector("#inbox-lab");
const start = lab.querySelector("#inbox-run");
const cancel = lab.querySelector("#inbox-stop");
const status = lab.querySelector("[role=status]");
const detail = lab.querySelector("#inbox-detail");
const summary = detail => document.dispatchEvent(new CustomEvent("guided-summary",{detail}));
const work_limit = "5000000";
const files = {
  "durable_inbox.model":"322435f3139a7cce92df50af0a51e64f053eff2b1575e287827f0f0550783349",
  "mapping.json":"7b4564d5633edcb1a1d2af68d10cf4b6f8d99d656ef6485ee72db93b656c20cf",
  "a.recording.json":"9b4be30bdcf371b889528fdf007e187a74f4a889a4dcf3056ff22e12dc1ededd",
  "b.recording.json":"3c534276e514809e1bc9c79bb84f5cf8b1a402cde5195ed74c249fd0ef6dfca7",
  "c.recording.json":"86d321f1bdad2541a5198be7721b7252f4ec8b20749d2287ed694e838e409108"
};

async function read(name,signal) {
  const link = document.querySelector('article a[download][href$="/'+name+'"]');
  const url = new URL(link.href);
  if (url.origin !== location.origin) throw Error();
  const response = await fetch(url,{signal,redirect:"error",credentials:"omit"});
  if (!response.ok) throw Error();
  const text = new TextDecoder("utf-8",{fatal:true,ignoreBOM:true}).decode(await response.arrayBuffer());
  if (await digest(text) !== files[name]) throw Error();
  return text;
}

// The lesson compares one specific request before the crash. Check both
// storage observations before attributing a disagreement to the marker.
function requireFirstCharge(fields, marked) {
  function field(name,kind) {
    const matches = fields.filter(item=>item.name===name);
    if (matches.length!==1 || matches[0].value.kind!==kind ||
        !Array.isArray(matches[0].value.value)) throw Error();
    return matches[0].value.value;
  }
  const atom = (value,sort,name)=>value.kind==="atom" &&
    value.value.sort===sort && value.value.name===name;
  const first = value=>atom(value,"Request","First");
  const inbox = field("inbox","set");
  const charges = field("applications","map").filter(([key])=>first(key));
  if (inbox.length!==(marked?1:0) || (marked && !first(inbox[0])) ||
      charges.length!==1 || !atom(charges[0][1],"Count","Once")) throw Error();
}

async function investigate(signal) {
  const [source,mapping,a,b,c] = await Promise.all(Object.keys(files).map(name=>read(name,signal)));
  const rows = [];
  const sourceHash = files["durable_inbox.model"];
  for (const [id,scenario,recording] of [["A","Safe",a],["B","Safe",b],["C","Split",c]]) {
    const answer = await executeTool("check_recording",{
      source,scenario,recording,mapping,mapping_kind:"observation",work_limit
    },signal);
    const {report} = answer;
    const {result} = report;
    if (report.schema !== "model-workbench/recording-check/v1" ||
        answer.source_sha256 !== sourceHash || report.source_sha256 !== sourceHash ||
        report.mapping_sha256 !== files["mapping.json"] || report.work_limit !== work_limit ||
        report.recording_sha256 !== await digest(recording) || report.property !== "AtMostOnce" || report.scenario !== scenario ||
        result.status !== answer.status || report.completion !== "complete") throw Error();
    if (id === "A") {
      const expected = result.expected_examples[0];
      if (result.status !== "mismatch" || result.step !== 2 || result.observed.command !== "deliver" ||
          result.observed.reply !== "effect_committed" || expected.reply !== "applied") throw Error();
      const args = result.observed.arguments;
      if (!Array.isArray(result.expected_examples) || !Array.isArray(args) ||
          result.expected_examples.length!==1 || expected.action!=="commit" ||
          args.length!==1 || args[0].name!=="request" || args[0].value.kind!=="atom" ||
          args[0].value.value.sort!=="Request" || args[0].value.value.name!=="First") throw Error();
      requireFirstCharge(result.observed.fields,false);
      requireFirstCharge(expected.fields,true);
      rows.push("A · Safe disagrees at command " + result.step + ". Delivery returned " +
        result.observed.reply + ". The atomic design expected " + expected.reply +
        ". Both show one charge for First. The receiver has no inbox marker. Safe requires a marker for First.");
    } else {
      const steps = JSON.parse(recording).steps;
      if (result.status !== "matched" || result.steps !== steps.length) throw Error();
      const actions = id === "B" ? ["submit","commit","crash","recover","duplicate","submit","commit"] :
        ["submit","apply","crash","recover","apply"];
      if (result.path.steps.length !== actions.length || !actions.every((action,i)=>
          result.path.steps[i].action === action)) throw Error();
      const retry = steps[4];
      const counts = retry.destination.find(field=>field.name==="applications").value.value;
      const count = counts.find(([request])=>request.value.name==="First")[1].value.name;
      const modeled = result.path.steps[4].destination.find(field=>field.name==="applications").value.value;
      if (modeled.find(([request])=>request.value.name==="First")[1].value.name !== count) throw Error();
      rows.push(id+" · "+scenario+" matches all "+result.steps+" commands. At command 5 the retry returned "+
        retry.reply+". Applications of First: "+count+".");
    }
  }
  const check = await executeTool("check_verified",{
    source,scenario:"Split",property:"AtMostOnce",solver:"auto",work_limit
  },signal);
  const selected = selection => selection.scenario === "Split" && selection.property === "AtMostOnce";
  const result = check.report.result;
  if (check.status !== "checked" || check.source_sha256 !== sourceHash ||
      result.source_sha256 !== sourceHash || !selected(result.selection) ||
      result.work_limit !== work_limit || result.verdict !== "violation") throw Error();
  const replay = await executeTool("replay",{source,trace:check.report.trace,work_limit},signal);
  if (replay.status !== "valid_replay" || replay.source_sha256 !== sourceHash ||
      !selected(replay.report.selection) || replay.work_limit !== work_limit ||
      replay.report.trace_sha256 !== await digest(check.report.trace) ||
      JSON.stringify(replay.report.witness) !== JSON.stringify(check.report.result.evidence.witness)) throw Error();
  rows.push("Separate design check · Split violates AtMostOnce. Replayed model actions: " +
    replay.report.witness.steps.map(step=>step.action).join(" → ")+".");
  return rows;
}

let active;
function clear() {
  active?.abort();
  active = undefined;
  detail.replaceChildren();
  detail.hidden = cancel.hidden = true;
  start.removeAttribute("aria-disabled");
  summary("");
}

start.onclick = async () => {
  if (active) return;
  clear();
  const controller = active = new AbortController();
  start.setAttribute("aria-disabled","true");
  cancel.hidden = false;
  status.textContent = "Checking three recordings and replaying the design failure…";
  try {
    const rows = await investigate(AbortSignal.any([controller.signal,AbortSignal.timeout(30000)]));
    if (active !== controller) return;
    for (const row of rows) {
      const item = document.createElement("li");
      item.textContent = row;
      detail.append(item);
    }
    status.textContent = "A recording can match a design that charges twice.";
    detail.hidden = false;
    summary("\n## Durable Inbox · three recordings and a separate model check\n\n"+
      rows.map(row=>"- "+row).join("\n")+"\n");
    if ([start,cancel].includes(document.activeElement)) detail.focus();
  } catch {
    if (active === controller) status.textContent = "Unresolved. Retry or check the files below with the CLI.";
  } finally {
    if (active === controller) {
      active = undefined;
      start.removeAttribute("aria-disabled");
      if (document.activeElement === cancel) start.focus();
      cancel.hidden = true;
    }
  }
};
cancel.onclick = () => { clear(); status.textContent = "Cancelled."; start.focus(); };
window.addEventListener("pagehide",()=>{ clear(); status.textContent = ""; });
lab.hidden = false;

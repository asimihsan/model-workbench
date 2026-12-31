import { executeTool } from "../../workbench/webmcp.js";
import { workspaceSourceDigest as digest } from "./rollback-workspace.js";

const lab = document.querySelector("#rust-lab");
const run = lab.querySelector("#rust-run");
const stop = lab.querySelector("#rust-stop");
const guess = lab.querySelector("#rust-guess");
const status = lab.querySelector("[role=status]");
const result = lab.querySelector("#rust-result");
const files = {
  "durable_inbox.model":"322435f3139a7cce92df50af0a51e64f053eff2b1575e287827f0f0550783349",
  "rust-effects.json":"b27edf5c13b4d1fd8ad715e4aa3ce2bca1fece38bf776f15f8b706ce17f354a5",
  "rust-inbox-volatile-v1.json":"12d32b092d181ed27d5fc4c4b13745925bd7427198dbe1b42eff5ec7f6f4f0af",
  "rust-inbox-repaired-v1.json":"6532da5721958bf1bb1500b68f68de331c499610c73caaf5032d2e7d3d9e6464"
};

async function read(name,signal) {
  const link = document.querySelector('article a[download][href$="/'+name+'"]');
  if (new URL(link.href).origin !== location.origin) throw Error();
  const response = await fetch(link.href,{signal,redirect:"error",credentials:"omit"});
  if (!response.ok) throw Error();
  const text = new TextDecoder("utf-8",{fatal:true,ignoreBOM:true}).decode(await response.arrayBuffer());
  if (await digest(text) !== files[name]) throw Error();
  return text;
}

function effects(fields) {
  const map = fields.find(field=>field.name==="applications").value.value;
  return map.find(([key])=>key.value.name==="First")[1].value.name;
}

// These fixtures have canonical binding order. Object key order is irrelevant.
function same(actual,expected) {
  if (actual===expected) return true;
  if (!actual || !expected || typeof actual!=="object" || typeof expected!=="object" ||
      Array.isArray(actual)!==Array.isArray(expected)) return false;
  const keys = Object.keys(expected);
  return keys.length===Object.keys(actual).length &&
    keys.every(key=>Object.hasOwn(actual,key) && same(actual[key],expected[key]));
}

function matchesEffects(state,recorded) {
  return same(state.filter(field=>field.name==="applications"),recorded);
}

async function compare(signal) {
  const [source,mapping,faulty,repaired] = await Promise.all(Object.keys(files).map(name=>read(name,signal)));
  const work_limit = "1000000";
  async function check(recording) {
    const answer = await executeTool("check_recording",{
      source,scenario:"Safe",recording,mapping,mapping_kind:"observation",work_limit
    },signal);
    const {report} = answer;
    const input = JSON.parse(recording);
    if (!same(report.instance,input.instance) || report.implementation_revision!==input.implementation_revision ||
        report.mapping_revision!==input.mapping_revision || typeof report.work!=="string" ||
        !/^[1-9][0-9]*$/.test(report.work) || Number(report.work)>Number(work_limit)) throw Error();
    if (report.schema !== "model-workbench/recording-check/v1" ||
        answer.source_sha256 !== files["durable_inbox.model"] || report.source_sha256 !== answer.source_sha256 ||
        report.mapping_sha256 !== files["rust-effects.json"] || report.work_limit !== work_limit ||
        report.recording_sha256 !== await digest(recording) || report.property !== "AtMostOnce" ||
        report.scenario !== "Safe" || report.completion !== "complete" ||
        report.result.status !== answer.status) throw Error();
    return report.result;
  }
  const bad = await check(faulty);
  const good = await check(repaired);
  const a = JSON.parse(faulty).steps;
  const b = JSON.parse(repaired).steps;
  const first = a.findIndex((step,i)=>effects(step.destination)!==effects(b[i].destination))+1;
  const actions = ["submit","commit","crash","recover","duplicate"];
  if (bad.status!=="mismatch" || bad.step!==first || first!==5 ||
      bad.observed.command!==a[4].command || bad.observed.reply!==a[4].reply ||
      !same(bad.observed.arguments,a[4].arguments) || !same(bad.observed.fields,a[4].destination) ||
      !same(bad.expected_examples,[{action:"duplicate",reply:b[4].reply,fields:b[4].destination}]) ||
      good.status!=="matched" || good.steps!==5 || good.path.steps.length!==5 ||
      !matchesEffects(good.path.initial,JSON.parse(repaired).initial)) throw Error();
  for (const [i,step] of b.entries()) {
    const model = good.path.steps[i];
    const args = step.arguments.map(({value})=>({name:"r",value}));
    if (model.action!==actions[i] || !same(model.arguments,args) ||
        !matchesEffects(model.destination,step.destination)) throw Error();
  }
  const rows = a.map((step,i)=>step.command+" · "+effects(step.destination)+" / "+effects(b[i].destination));
  return {first,rows};
}

function summary(detail) {
  document.dispatchEvent(new CustomEvent("guided-summary",{detail}));
}
let active;
function clear() {
  active?.abort();
  active = undefined;
  run.disabled = guess.disabled = false;
  stop.hidden = true;
  result.hidden = true;
  result.replaceChildren();
  status.textContent = "";
  summary("");
}
guess.onchange = clear;
run.onclick = async () => {
  clear();
  const controller = active = new AbortController();
  const signal = AbortSignal.any([controller.signal,AbortSignal.timeout(30000)]);
  stop.hidden = false;
  stop.focus({preventScroll:true});
  run.disabled = guess.disabled = true;
  status.textContent = "Checking two recordings…";
  try {
    const {first,rows} = await compare(signal);
    signal.throwIfAborted();
    const heading = "Effects for First · faulty / repaired";
    const explanation = "Both workers replied accepted every time. The crash erased a marker in the faulty worker. Only the retry exposed the loss. Safe first disagrees at command "+first+" and matches all five repaired commands. This checks one recorded execution per worker.";
    const list = document.createElement("ol");
    for (const text of rows) {
      const item = document.createElement("li");
      item.textContent = text;
      list.append(item);
    }
    const note = document.createElement("p");
    note.textContent = explanation;
    result.append(heading,list,note);
    result.hidden = false;
    status.textContent = !guess.value ? "Compare the logs." :
      guess.value===String(first) ? "Your prediction matches the logs." : "The first visible change comes at the retry.";
    summary("\n\n## Rust inbox recordings\n\n"+heading+"\n\n"+rows.map((row,i)=>(i+1)+". "+row).join("\n")+"\n\n"+explanation+"\n");
    if (document.activeElement===stop) result.focus();
  } catch {
    if (controller===active) status.textContent = "Could not verify both recordings. Reload or run the Rust test below.";
  } finally {
    if (controller===active) {
      run.disabled = guess.disabled = false;
      if (document.activeElement===stop) run.focus();
      stop.hidden = true;
      active = undefined;
    }
  }
};
stop.onclick = ()=>{clear();status.textContent = "Cancelled.";run.focus();};
window.addEventListener("pagehide",clear);
lab.hidden = false;

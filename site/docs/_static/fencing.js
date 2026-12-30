import { checkExercise } from "./checked-exercise.js";

const lab = document.querySelector("#fence-lab");
const run = lab.querySelector("#fence-run");
const stop = lab.querySelector("#fence-stop");
const status = lab.querySelector("[role=status]");
const grid = lab.querySelector(".fence-grid");
const choices = grid.querySelector("[role=group]");
const detail = grid.querySelector("#fence-detail");
const summary = detail => document.dispatchEvent(new CustomEvent("guided-summary", {detail}));

const questions = [
  ["Safe","GrantAloneIsNotFence","Can Alice’s value coexist with Bob’s lease?",
    "Yes. A snapshot alone cannot tell you whether the old write arrived before or after the grant."],
  ["Safe","GrantBlocksFirstOldWrite","Does granting the lease stop Alice?",
    "No. The lease is already New when applied changes from Zero to One. This refutes the stronger claim about the grant. Safe permits this write before acknowledgement."],
  ["Safe","NoStaleWrites","Does a durable fence protect Bob?",
    "After storage acknowledges Two, it rejects older tokens across restarts in this finite model. This guarantee begins at acknowledgement."],
  ["Safe","NewOwnerWrote","Can Bob still write?",
    "Yes. Find deliver(Bob) and compare it with fence(). The final state shows both effects but leaves their order open. One write cannot establish eventual delivery."],
  ["LeaseOnly","NoStaleWrites","What if storage ignores the fence?",
    "Storage accepts One even though it acknowledged Two. A lease alone cannot protect Bob’s write."],
  ["VolatileFence","NoStaleWrites","What if storage restarts?",
    "Restart resets stored to Zero. The observer still records the acknowledgement of Two. Accepting Alice’s token One breaks that promise."]
];

function node(tag, text) {
  const element = document.createElement(tag);
  element.textContent = text;
  return element;
}

function trace(witness) {
  if (!witness) return [];
  const fields = state => Object.fromEntries(state.map(({name, value}) =>
    [name, value.kind === "atom" ? value.value.name : value.value]));
  let before = fields(witness.initial);
  return witness.steps.map((step, index) => {
    const after = fields(step.destination);
    const changes = ["lease","stored","acknowledged","applied","stale"]
      .filter(key => before[key] !== after[key])
      .map(key => key + " " + before[key] + " → " + after[key]);
    if (step.action === "deliver") {
      for (const key of ["acknowledged", "stale"]) {
        if (before[key] === after[key]) changes.push(key + " stays " + after[key]);
      }
    }
    before = after;
    const args = step.arguments.map(arg => arg.value.value.name);
    return [`State ${index} → ${index + 1}`, step.action + "(" + args.join(", ") + ")", ...changes].join(" · ");
  });
}

function showResult() {
  detail.focus({preventScroll:true});
  detail.firstElementChild.scrollIntoView({block:"center"});
}

function display(rows, digest) {
  if (rows.length !== questions.length) throw Error();
  const sections = questions.map(([scenario, property, question, explanation]) => {
    const row = rows.find(r => r.selection.scenario === scenario && r.selection.property === property);
    const steps = trace(row.witness);
    const title = scenario + " / " + property;
    const result = row.outcome + " · " + row.stats.states + " states" + (steps.length ? " · replay verified" : "");
    const button = node("button", question);
    button.type = "button";
    button.setAttribute("aria-pressed","false");
    button.setAttribute("aria-controls", detail.id);
    choices.append(button);
    const select = () => {
      for (const other of choices.children) other.setAttribute("aria-pressed", String(other === button));
      const back = node("button", "Choose another question");
      back.type = "button";
      back.onclick = () => button.focus();
      detail.replaceChildren(node("strong", title), node("p", result), node("p", explanation), back);
      if (steps.length) {
        const list = document.createElement("ol");
        list.append(...steps.map(step => node("li", step)));
        detail.append(node("small","Selected fields after each step"), list);
      }
    };
    button.onclick = () => {
      select();
      showResult();
    };
    if (property === "GrantBlocksFirstOldWrite") select();
    return ["### " + title, result, ...steps.map(step => "- " + step)].join("\n");
  });
  summary("\n## Guided Fencing results\n\nModel SHA-256 " + digest + "\n\n" + sections.join("\n\n") + "\n");
  grid.hidden = false;
}

run.onclick = async () => {
  if (run.getAttribute("aria-disabled") === "true") return;
  run.focus({preventScroll:true});
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 30000);
  stop.onclick = () => controller.abort("cancel");
  run.setAttribute("aria-disabled", "true");
  stop.hidden = false;
  grid.hidden = true;
  choices.replaceChildren();
  detail.replaceChildren();
  summary("");
  status.textContent = "Checking the model and replaying witnesses…";
  try {
    const data = JSON.parse(document.querySelector("#fence-data").textContent);
    const rows = await checkExercise(data, controller.signal);
    controller.signal.throwIfAborted();
    display(rows, data.digest);
    if (document.activeElement === run || document.activeElement === stop) showResult();
    status.textContent = "Six checks complete. Five traces replayed. Compare the grant claim with the two broken policies.";
  } catch {
    status.textContent = controller.signal.reason === "cancel" ? "Cancelled." :
      "Could not verify all results. Retry or run the commands below.";
  } finally {
    clearTimeout(timer);
    if (document.activeElement === stop) run.focus();
    stop.hidden = true;
    run.removeAttribute("aria-disabled");
  }
};
lab.hidden = false;

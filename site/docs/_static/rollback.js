import { guidedResults } from "./lesson-results.js";
import { coverageSummary, verifyLessonReplay } from "./rollback-coverage.js";
import { attachDeclarationPicker } from "./rollback-declarations.js";
import { lessonReplyValidator, staleLessonFrame, workerFrameValidator } from "./lesson-wire.js";
import { modelFile, readWorkspaceModel, requireWorkspaceSource, savedWorkspaceTrace, workspaceCommand, workspaceFiles, workspaceSourceDigest } from "./rollback-workspace.js";

// Keep each exercise local to this document and its dedicated engine worker.
const lesson = document.querySelector("#rollback-lesson");
function readExercise() {
  try {
    const data = JSON.parse(document.getElementById("rollback-exercise").textContent);
    const fields = ["model", "baseline", "alternative", "invariant", "completion", "trace", "source", "source_sha256"];
    if (fields.every(key => typeof data[key] === "string" && data[key].trim())
        && /^[a-f0-9]{64}$/.test(data.source_sha256)
        && Number.isSafeInteger(data.work) && data.work > 0) return data;
  } catch {
    // Keep the native walkthrough available if the embedded exercise is missing or damaged.
  }
}

const exercise = lesson && readExercise();
if (exercise) {
  const byId = id => lesson.querySelector("#" + id);
  const fallback = document.getElementById("lesson-fallback");
  const editor = byId("lesson-source");
  const output = byId("lesson-result");
  const raw = byId("lesson-evidence");
  const run = byId("lesson-run");
  const cancel = byId("lesson-cancel");
  const reset = byId("lesson-reset");
  const download = byId("lesson-download");
  const prompt = byId("lesson-prompt");
  const {invariant: property, alternative, completion, source: original} = exercise;
  const small = byId("lesson-small");
  const unresolved = "The check ran out of work. This question remains unresolved.";
  const limit = String(exercise.work);
  const guard = "when queueCanTake(pending, id, order == Fifo)";
  const blocked = "when false and queueCanTake(pending, id, order == Fifo)";
  const steps = [
    ["Run the check", "Which release will run after both commands arrive?"],
    ["Replay the trace", "Read the delivery order below. Can the same actions run again?"],
    ["Try FIFO", "With first-in, first-out delivery (FIFO), which call will be blocked?"],
    ["Check FIFO", "Blocking this trace answers one question. Check every reachable FIFO state."],
    ["Find an empty queue", "Can the operator publish both commands and the device finish delivery?"],
    ["Disable delivery and check", "What if delivery never runs? Predict whether the invariant will still hold."],
    ["Check completion again", "Can the queue still empty after both commands are published?"],
    ["Restore delivery and check", "Restore the guard and look for a completed delivery again."],
  ];
  const results = guidedResults(steps, limit);
  const workspaceForm = byId("workspace-form");
  const workspaceRun = byId("workspace-run");
  const workspaceCancel = byId("workspace-cancel");
  const workspaceOutput = byId("workspace-result");
  const workspaceRaw = byId("workspace-evidence");
  const workspaceDownload = byId("workspace-download");
  const workspaceClear = byId("workspace-clear");
  const workspaceModel = byId("workspace-model");
  const workspaceModelStatus = byId("workspace-model-status");
  const commandPreview = byId("workspace-command");
  const settings = Object.fromEntries(["operation", "scenario", "property", "alternative", "work"]
    .map(name => [name, byId("workspace-" + name)]));
  let workspaceTrace, importedSource;
  let workspaceFilename = modelFile;
  let fileRevision = 0;
  const currentSource = () => importedSource ?? editor.value;
  const declarations = attachDeclarationPicker(byId, settings, currentSource);
  const readDeclarations = byId("workspace-read-declarations");
  let worker, timer, trace, pending;
  let baseline;
  let step = 0;
  let serial = 0;

  function stop() {
    clearTimeout(timer);
    worker?.terminate();
    worker = pending = currentRequest = undefined;
    cancel.hidden = true;
    workspaceCancel.hidden = true;
    run.disabled = false;
    updateWorkspace();
  }

  function restart(message, keepWorkspace = false) {
    if (!keepWorkspace) stop();
    trace = baseline = undefined;
    download.hidden = true;
    results.reset();
    step = 0;
    output.textContent = message;
    raw.textContent = "";
    advance();
  }

  function advance() {
    byId("lesson-budget").hidden = step !== 0;
    run.hidden = step === steps.length;
    if (run.hidden) {
      prompt.textContent = "Explain why a passing check alone could hide a broken delivery worker.";
    } else {
      [run.textContent, prompt.textContent] = steps[step];
    }
  }

  function calls(witness) {
    return witness.steps.map((action, index) => {
      const argument = action.arguments.map(arg => arg.value.value?.name ?? arg.name).join(", ");
      return (index + 1) + ". " + action.action + "(" + argument + ")";
    });
  }

  function explainCutoff() {
    output.textContent = unresolved;
    if (step === 0 && small.checked) {
      output.textContent += " Clear the one-unit limit and run the check again.";
    }
    return "cutoff";
  }

  async function show(response, request, stillActive) {
    raw.textContent = JSON.stringify(response, null, 2);
    if (typeof response.ok !== "boolean") throw Error("Unexpected worker status.");
    if (!response.ok) {
      if (response.error.kind === "cutoff" && request.operation === "check") return explainCutoff();
      output.textContent = response.error.message;
      return;
    }
    const report = response.report;
    if (request.operation === "invariant_coverage") {
      const summary = await coverageSummary(request, report, step === 3);
      if (!stillActive()) return;
      if (!summary) return explainCutoff();
      output.textContent = summary;
      step++;
      advance();
      return;
    }
    if (report.kind !== request.operation) throw Error("Unexpected response.");
    if (step === 1) {
      await verifyLessonReplay(request, report);
      if (!stillActive()) return;
      if (!baseline?.witness || JSON.stringify(report.witness) !== JSON.stringify(baseline.witness)
          || JSON.stringify(report.selection) !== JSON.stringify(baseline.selection)) {
        throw Error("Replay differs from the saved execution.");
      }
      output.textContent = ["Replay verified. The saved actions and states agree with this model.",
        ...calls(report.witness)].join("\n");
    } else if (step === 2) {
      if (report.status !== "complete") {
        output.textContent = report.status === "cutoff"
          ? "The comparison remains unresolved. It ran out of work. Try this step again."
          : "The comparison did not complete. Inspect the evidence below.";
        if (report.status === "cutoff" && report.mode === "behavior" && report.property === property) return "cutoff";
        return;
      }
      const call = report.assessment?.path?.blocked_step;
      const replay = report.baseline?.replay;
      if (report.mode !== "behavior" || report.property !== property
          || report.baseline?.origin !== "supplied" || replay?.status !== "verified"
          || replay.trace !== trace || report.alternative?.scenario !== alternative
          || report.assessment?.status !== "complete"
          || report.assessment.disposition !== "blocked" || !call) {
        output.textContent = "The comparison did not establish a blocked call. Inspect the evidence below.";
        return;
      }
      const saved = baseline.witness.steps[call.call - 1];
      if (!Number.isSafeInteger(call.call) || !saved || saved.action !== call.action
          || JSON.stringify(saved.arguments) !== JSON.stringify(call.arguments)) {
        throw Error("Blocked call differs from saved trace.");
      }
      output.textContent = "Saved execution blocked at call " + call.call + ".\n"
        + calls(baseline.witness)[call.call - 1];
    } else {
      if (request.scenario !== report.selection.scenario || request.property !== report.selection.property
          || typeof report.stats.states !== "string" || !/^(0|[1-9][0-9]*)$/.test(report.stats.states)) {
        throw Error("Unexpected selection or state count.");
      }
      if (["violation", "found"].includes(report.outcome)
          && (!Array.isArray(report.witness?.steps) || typeof report.trace !== "string" || !report.trace)) {
        throw Error("Missing execution evidence.");
      }
      if (report.trace && request.source === original) {
        const {payload} = JSON.parse(report.trace);
        if (payload.source_sha256 !== exercise.source_sha256
            || payload.scenario !== request.scenario || payload.property !== request.property) {
          throw Error("Trace does not belong to this exercise.");
        }
      }
      const lines = [report.selection.scenario + " · " + report.selection.property,
        report.outcome + " · " + report.stats.states + " states explored"];
      if (report.witness) lines.push(...calls(report.witness));
      output.textContent = lines.join("\n");
      if (report.outcome === "cutoff") {
        return explainCutoff();
      }
      const expected = ["violation", null, null, "holds", "found", "holds", "unreachable", "found"];
      if (report.outcome !== expected[step] || (step === 0 && !report.trace)) {
        output.textContent += "\nThis result differs from the exercise. Inspect the source or reset the lesson.";
        return;
      }
      if (step === 0) {
        if (request.source === original) {
          const final = report.witness.steps.at(-1).destination;
          const release = field => final.find(entry => entry.name === field).value.value[0][1].value.name;
          output.textContent += "\nOperator requested " + release("intent") +
            ". Device runs " + release("running") + ".";
        }
        baseline = report;
        trace = report.trace;
        download.hidden = false;
      }
      if (step === 6) {
        output.textContent += "\nThe condition never occurs. The invariant can pass even if delivery is broken.";
      }
    }
    step++;
    advance();
  }

  function buildWorkspaceCommand() {
    const fields = Object.fromEntries(Object.entries(settings).map(([key, input]) => [key, input.value]));
    return workspaceCommand(fields, currentSource(), workspaceTrace, exercise.work, workspaceFilename);
  }

  function updateWorkspace() {
    declarations.update(workspaceTrace);
    readDeclarations.disabled = Boolean(pending);
    byId("workspace-selection").hidden = settings.operation.value !== "check";
    byId("workspace-comparison").hidden = settings.operation.value !== "contrast";
    byId("workspace-trace-status").textContent = workspaceTrace
      ? "Saved trace for " + workspaceTrace.selection.scenario + " · " + workspaceTrace.selection.property + "."
      : "No saved trace.";
    workspaceDownload.hidden = workspaceClear.hidden = !workspaceTrace;
    workspaceClear.disabled = Boolean(pending);
    const inputStatus = byId("workspace-input-status");
    try {
      commandPreview.value = ["model-workbench", ...buildWorkspaceCommand().args].join(" ");
      inputStatus.textContent = "";
      workspaceRun.disabled = Boolean(pending);
    } catch (error) {
      commandPreview.value = "";
      inputStatus.textContent = error.message;
      workspaceRun.disabled = true;
    }
  }

  function clearWorkspace(message = "") {
    workspaceTrace = undefined;
    workspaceOutput.textContent = message;
    workspaceRaw.textContent = "";
    updateWorkspace();
  }

  async function showWorkspace(response, request, stillActive) {
    workspaceRaw.textContent = JSON.stringify(response, null, 2);
    if (typeof response.ok !== "boolean") throw Error("Unexpected worker status.");
    if (!response.ok) {
      workspaceOutput.textContent = response.error.kind === "cutoff" ? unresolved : response.error.message;
      return;
    }
    const report = response.report;
    if (report.kind !== request.operation) throw new Error("Unexpected response.");
    if (request.operation === "check") {
      if (report.selection?.scenario !== request.scenario || report.selection.property !== request.property
          || !["holds", "violation", "found", "unreachable", "instance_found", "instance_not_found", "cutoff"]
            .includes(report.outcome)) throw new Error("Unexpected check result.");
      if (report.outcome === "cutoff") {
        workspaceOutput.textContent = unresolved;
        return;
      }
      const lines = [request.scenario + " · " + request.property + " · " + report.outcome];
      if (report.witness) lines.push(...calls(report.witness));
      if (["violation", "found"].includes(report.outcome)) {
        const digest = request.source === original ? exercise.source_sha256
          : await workspaceSourceDigest(request.source);
        if (!stillActive()) return;
        const candidate = savedWorkspaceTrace(request, report, digest);
        if (!candidate) lines.push(report.trace
          ? "The trace exceeds this workspace's 1 MiB limit."
          : "The check returned no execution trace.");
        else if (workspaceTrace) lines.push("Kept the saved trace. Clear it before saving a different execution.");
        else {
          workspaceTrace = candidate;
          lines.push("Saved the execution.");
        }
      }
      workspaceOutput.textContent = lines.join("\n");
      updateWorkspace();
    } else if (request.operation === "replay") {
      await verifyLessonReplay(request, report);
      if (!stillActive()) return;
      if (JSON.stringify(report.witness) !== JSON.stringify(workspaceTrace.witness)
          || JSON.stringify(report.selection) !== JSON.stringify(workspaceTrace.selection)) {
        throw new Error("Replay differs from the saved execution.");
      }
      workspaceOutput.textContent = ["Replay verified.", ...calls(report.witness)].join("\n");
    } else {
      if (report.status !== "complete") {
        workspaceOutput.textContent = report.status === "cutoff"
          ? unresolved : "The comparison did not complete. Inspect the response below.";
        return;
      }
      if (report.mode !== "behavior" || report.property !== request.property
          || report.baseline?.scenario !== request.baseline || report.alternative?.scenario !== request.alternative
          || report.baseline?.origin !== "supplied" || report.baseline?.replay?.status !== "verified"
          || report.baseline.replay.trace !== request.baseline_trace) throw new Error("Unexpected comparison.");
      workspaceOutput.textContent = [
        "Saved execution · " + (report.assessment?.disposition ?? "unresolved"),
        "Independent " + request.alternative + " check · " + (report.alternative.result?.outcome ?? "unresolved"),
      ].join("\n");
    }
  }

  function fail(message) {
    const target = currentRequest?.output ?? output;
    stop();
    fallback.hidden = false;
    target.textContent = message;
  }

  let currentRequest;
  function execute(request, workspace = false) {
    fallback.hidden = true;
    if (!workspace) results.hide();
    currentRequest = request.operation === "describe"
      ? {request, output: declarations.status, show: declarations.show}
      : workspace
        ? {request, output: workspaceOutput, raw: workspaceRaw, show: showWorkspace}
        : {request, output, raw, show};
    const id = String(++serial);
    pending = id;
    run.disabled = true;
    workspaceRun.disabled = true;
    workspaceClear.disabled = true;
    readDeclarations.disabled = true;
    (workspace ? workspaceCancel : cancel).hidden = false;
    currentRequest.output.textContent = request.operation === "describe"
      ? "Reading declared checks…" : "Checking…";
    if (currentRequest.raw) currentRequest.raw.textContent = "";
    timer = setTimeout(() => fail("The worker timed out. Try again or use the CLI steps below."), 30000);
    if (!worker) {
      const instance = new Worker(new URL("../../workbench/pkg/engine-worker.js", import.meta.url),
        {type: "module"});
      worker = instance;
      instance.onerror = () => {
        if (worker === instance) fail("The browser engine could not load. Try again or use the CLI steps below.");
      };
      instance.onmessage = async event => {
        if (worker !== instance) return;
        const current = currentRequest;
        const stillActive = () => worker === instance && currentRequest === current;
        try {
          const message = JSON.parse(event.data);
          if (!current || staleLessonFrame(message,pending,pending)) return;
          const isEnvelope = await workerFrameValidator();
          if (!stillActive()) return;
          if (!isEnvelope(message)) throw Error("Invalid lesson Worker envelope.");
          if (message.type === "error") return fail(message.message);
          if (message.type !== "result" || current.handling) return;
          current.handling = true;
          const validate = await lessonReplyValidator(current.request.operation);
          if (!stillActive()) return;
          const reply = JSON.parse(message.response);
          if (!validate(reply)) throw Error("Invalid lesson engine reply.");
          const before = step;
          const status = await current.show(reply, current.request, stillActive);
          if (!stillActive()) return;
          if (current.show === show && !importedSource &&
              current.request.source === ([5, 6].includes(before) ? original.replace(guard, blocked) : original)) {
            const complete = step === before + 1;
            if (complete || status === "cutoff") {
              results.record(before, output.textContent, current.request.work_limit ?? current.request.options.work_limit, complete);
            }
          }
          clearTimeout(timer);
          pending = currentRequest = undefined;
          run.disabled = false;
          cancel.hidden = true;
          workspaceCancel.hidden = true;
          updateWorkspace();
        } catch {
          if (stillActive()) fail("Could not interpret the engine response. Reset the lesson to retry.");
        }
      };
    }
    worker.postMessage(JSON.stringify({id, revision: id, request: JSON.stringify(request)}));
  }

  run.onclick = () => {
    if (step === 5 || step === 7) {
      const after = step === 5 ? blocked : guard;
      const disabled = original.replace(guard, blocked);
      if (original.split(guard).length !== 2 || ![original, disabled].includes(currentSource())) {
        return fail("The guided edit requires the original model. Reset the lesson to try it.");
      }
      const next = step === 5 ? disabled : original;
      if (currentSource() !== next) {
        fileRevision++;
        importedSource = undefined;
        editor.value = next;
        trace = baseline = undefined;
        download.hidden = true;
        clearWorkspace("Source changed. The workspace trace was cleared.");
      }
      byId("lesson-code").open = true;
      const start = editor.value.indexOf(after);
      editor.setSelectionRange(start, start + after.length);
      editor.scrollTop = (editor.value.slice(0, start).split("\n").length - 3)
        * parseFloat(getComputedStyle(editor).lineHeight);
    }
    const source = currentSource();
    try {
      if (step === 1) execute({operation:"replay", source, trace, work_limit:limit});
      else if (step === 2) execute({operation:"contrast", source, mode:"behavior",
        baseline:exercise.baseline, alternative, property, baseline_trace:trace, work_limit:limit});
      else if (step === 3 || step === 5) execute({operation:"invariant_coverage",
        source, scenario:alternative, property, work_limit:limit});
      else execute({operation:"check", source, scenario:step === 0 ? exercise.baseline : alternative,
        property:[4,6,7].includes(step) ? completion : property, options:{work_limit:step === 0 && small.checked ? "1" : limit}});
    } catch {
      fail("Could not start the exercise. Use the instructions below.");
    }
  };
  function save(text, type, filename) {
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([text], {type}));
    link.download = filename;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  }
  byId("lesson-model").onclick = () => save(currentSource(), "text/plain", workspaceFilename);
  download.onclick = () => {
    if (trace) save(trace, "application/json", exercise.trace);
  };
  function describeWorkspace() {
    if (pending) return;
    const source = currentSource();
    try {
      requireWorkspaceSource(source);
    } catch (error) {
      declarations.status.textContent = error.message;
      return;
    }
    try {
      execute({operation: "describe", source}, true);
    } catch {
      fail("Could not read declared checks.");
    }
  }
  readDeclarations.onclick = describeWorkspace;
  settings.work.value = limit;
  workspaceModel.onchange = async () => {
    const [file] = workspaceModel.files;
    workspaceModel.value = "";
    if (!file) return;
    const revision = ++fileRevision;
    try {
      const loaded = await readWorkspaceModel(file);
      if (revision !== fileRevision) return;
      importedSource = loaded.source;
      workspaceFilename = loaded.filename;
      editor.value = loaded.source;
      restart("Model opened. Reset the lesson to restore Rollback.");
      declarations.clear();
      clearWorkspace();
      workspaceModelStatus.textContent = "Opened " + workspaceFilename + ". Source and traces stay in this browser.";
      describeWorkspace();
    } catch (error) {
      if (revision === fileRevision) workspaceModelStatus.textContent = error.message;
    }
  };
  byId("workspace-download-model").onclick = () => save(currentSource(), "text/plain", workspaceFilename);
  workspaceForm.oninput = event => {
    if (!Object.values(settings).includes(event.target)) return;
    if (pending && currentRequest?.output === workspaceOutput) stop();
    workspaceOutput.textContent = "";
    workspaceRaw.textContent = "";
    updateWorkspace();
  };
  workspaceForm.onsubmit = event => {
    event.preventDefault();
    if (pending) return;
    try {
      execute(buildWorkspaceCommand().request, true);
    } catch {
      fail("Could not start the command. Use the CLI steps below.");
    }
  };
  workspaceCancel.onclick = () => {
    if (currentRequest?.raw === workspaceRaw) workspaceRaw.textContent = "";
    fail("Cancelled. Run the command again when ready.");
  };
  workspaceClear.onclick = () => clearWorkspace("Saved trace cleared.");
  workspaceDownload.onclick = () => {
    if (workspaceTrace) save(workspaceTrace.trace, "application/json", workspaceFiles(workspaceFilename).trace);
  };
  small.onchange = () => restart("Work limit changed. Run the check again.",
    currentRequest?.output === workspaceOutput || currentRequest?.output === declarations.status);
  editor.oninput = () => {
    fileRevision++;
    importedSource = undefined;
    declarations.clear();
    workspaceModelStatus.textContent = "Model edited.";
    restart("Source changed. Run a new investigation.");
    clearWorkspace("Source changed. The workspace trace was cleared.");
  };
  cancel.onclick = () => fail("Cancelled. Run this step again when ready.");
  reset.onclick = () => {
    small.checked = false;
    fileRevision++;
    importedSource = undefined;
    workspaceFilename = modelFile;
    workspaceModelStatus.textContent = "";
    declarations.clear();
    editor.value = original;
    restart("");
    workspaceForm.reset();
    settings.work.value = limit;
    clearWorkspace();
  };
  editor.value = original;
  restart("");
  fallback.hidden = true;
  lesson.hidden = false;
}

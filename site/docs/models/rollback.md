(rollback-interactive)=
# Can an upgrade undo a rollback?

A device runs V1. An operator releases V2, making a new version available,
and sends an instruction to install it. After finding a bug, the operator
sends a rollback to return to V1. Predict which version should run once
both instructions arrive.

All you need is a browser. Find the command that changes the final
release, try a different delivery order, and check whether a passing
result means the device actually received both commands.

```{raw} html
<p id="lesson-fallback">For the command-line version, follow the steps under
<a href="#run-the-checks-locally">Run the checks locally</a>.</p>
<section id="rollback-lesson" aria-label="Interactive rollback investigation" hidden>
  <p>Try the investigation here. Your edits stay in this browser.</p>
  <details id="lesson-code">
    <summary>Inspect or edit the complete model</summary>
    <textarea id="lesson-source" aria-label="Rollback model" spellcheck="false" wrap="off" rows="10"></textarea>
  </details>
  <p id="lesson-budget"><label><input type="checkbox" id="lesson-small">
    Try the first check with just one work unit</label></p>
  <p id="lesson-prompt" aria-live="polite"></p>
  <button id="lesson-run" type="button"></button>
  <button id="lesson-cancel" type="button" hidden>Cancel</button>
  <button id="lesson-reset" type="button">Reset lesson</button>
  <pre id="lesson-result" role="status"></pre>
  <button id="lesson-model" type="button">Download current model</button>
  <button id="lesson-download" type="button" hidden>Download failure trace</button>
  <p><a href="#keep-a-replay-for-later">Keep a replay for later</a></p>
  <details><summary>Inspect the engine response</summary><pre id="lesson-evidence"></pre></details>
  <details id="lesson-workspace">
    <summary>Try your own commands</summary>
    <p>Check the model above or open a different model in this workspace.
      Save one trace, then replay it or compare it with another scenario.
      Download the model and trace before editing the source.
      The workspace retains up to 1 MiB per trace.</p>
    <p>Choose a scenario and property from the opened model.
      After editing the source, choose <strong>Read declared checks</strong> to refresh the choices.
      To replay the retained execution here, choose <strong>Replay saved trace</strong>.
      Clear the saved trace before saving a different one.</p>
    <p><label for="workspace-model">Open model in this workspace</label>
      <input type="file" id="workspace-model" accept=".model,text/plain"></p>
    <p id="workspace-model-status" role="status"></p>
    <button id="workspace-read-declarations" type="button">Read declared checks</button>
    <p id="workspace-declaration-status" role="status"></p>
    <datalist id="workspace-scenarios"></datalist>
    <datalist id="workspace-properties"></datalist>
    <datalist id="workspace-alternatives"></datalist>
    <form id="workspace-form">
      <label for="workspace-operation">Command</label>
      <select id="workspace-operation">
        <option value="check">Check</option>
        <option value="replay">Replay saved trace</option>
        <option value="contrast">Compare with another scenario</option>
      </select>
      <div id="workspace-selection">
        <label for="workspace-scenario">Scenario</label>
        <input id="workspace-scenario" list="workspace-scenarios" value="reorderable" maxlength="128" spellcheck="false">
        <label for="workspace-property">Property</label>
        <input id="workspace-property" list="workspace-properties" value="ConvergedWhenQuiescent" maxlength="128" spellcheck="false">
      </div>
      <div id="workspace-comparison" hidden>
        <label for="workspace-alternative">Alternative scenario</label>
        <input id="workspace-alternative" list="workspace-alternatives" value="fifo" maxlength="128" spellcheck="false">
      </div>
      <label for="workspace-work">Work limit</label>
      <input id="workspace-work" inputmode="numeric" maxlength="16">
      <p id="workspace-trace-status" role="status"></p>
      <p id="workspace-input-status" role="status"></p>
      <label for="workspace-command">Equivalent CLI command</label>
      <textarea id="workspace-command" rows="3" readonly wrap="soft"></textarea>
      <button id="workspace-run" type="submit">Run command</button>
      <button id="workspace-cancel" type="button" hidden>Cancel command</button>
      <button id="workspace-download-model" type="button">Download workspace model</button>
      <button id="workspace-download" type="button" hidden>Download saved trace</button>
      <button id="workspace-clear" type="button" hidden>Clear saved trace</button>
    </form>
    <pre id="workspace-result" role="status"></pre>
    <details><summary>Inspect the command response</summary><pre id="workspace-evidence"></pre></details>
  </details>
</section>
```

## Read the guarantee

Compare the operator's requested release (`intent`) with the device's
installed release (`running`) in the final state. The model calls the
device `Quiescent` when the operator has sent both commands and the
queue is empty.

```text
invariant ConvergedWhenQuiescent = Quiescent implies running == intent
```

The expression `A implies B` means “if A, then B.” If the device is
quiescent, the two releases must agree. When the queue still contains a
command, this rule places no restriction on the running release.

## Replay the failure

Choose **Replay the trace** in the lesson. Which command arrived first?
Read the final delivery and compare it with the operator’s intent.
You can replay, compare and check both policies without leaving this page.

### Keep a replay for later

If you want to reopen an edited model and its exact trace in a later session,
save the pair before changing the model.

1. Choose **Run the check**, then **Download current model** and
   **Download failure trace**. Keep the two files together.
2. In the {workbench}`browser workbench`, choose **Open model** and
   select the saved `.model` file. Wait for the model to load.
3. Choose **Open trace**, select the saved `.json` file, then choose
   **Replay trace**. In the witness, enter `4` in **State** and press Tab.
   Which release did the last delivery install?

Replay checks the exact source and saved actions. Even adding a comment
changes the source digest. If you edit the model, run a new check and
save a fresh pair of files. For the guided delivery edits, reset the
lesson first.

## Check what ordered delivery fixes

Use the [CLI contrast guide](../how-to.md#rollback-policy-contrast)
to follow those same calls under first-in, first-out delivery.
Does the trace still work? What else does the separate FIFO check establish?

```{raw} html
<details><summary>Worked answer for the two delivery orders</summary>
<p>With reordering, the rollback arrives first. The delayed upgrade leaves
the device on V2. FIFO blocks the third call because it tries to deliver
the rollback while the upgrade is still at the front of the queue.</p>
<p>A separate check explores all six reachable FIFO states. Whenever both
messages arrive, the device ends up on V1. Both messages can arrive,
and the model also permits waiting forever.</p></details>
```

## Try a different problem

Two queue workers pass the same safety check. Would you deploy either one? [Compare the workers](../retry-backlog-tutorial.md#compare-workers)
in your browser. Try to explain the difference before opening the hints.

## Run the checks locally

From the repository root, use the [release build](../getting-started.md)
and Fish. The first check exits with status 1 because it finds the
delayed upgrade. Continue with replay, then contrast that same trace
with ordered delivery.

```{workbench-tutorial} rollback
```

Look for `blocked call=3` in the comparison. The independent FIFO check
reports `holds`. The last check finds an execution where both commands
arrive. Which of those results would change if delivery stopped?

## Check that delivery can happen

Predict what the invariant will report if a bug prevents delivery.

In the [interactive investigation](#rollback-interactive), run the check,
replay its trace and try FIFO. Then choose **Check FIFO**.
The browser measures both outcomes of `Quiescent`. Choose **Find an empty queue**
to see a completed delivery. Continue to **Disable
delivery and check**. Which outcomes did you see this time? Choose **Check completion again** to test whether an empty
queue is still reachable after publication. The lesson restores the
working guard in the final step.

To require both outcomes in CI, run the native branch probe from the
repository root.

```fish
target/release/model-workbench quality examples/rollback/rollback.model \
  examples/rollback/branch-coverage.json
```

The probe selects the implication in `ConvergedWhenQuiescent` under
`fifo`. It requires the invariant to hold and the condition
`Quiescent` to evaluate both false and true. Expect a met judgement
and visits to arms 0 and 1.

(block-delivery-and-check-again)=
## Block delivery and check again

The next command writes a copy with one change. The delivery guard starts
with `false and`, so the device can never take a command from the queue.
The helper also binds the probe to the copy's source and byte range.

```fish
set exercise_dir (mktemp -d)
python3 examples/rollback/coverage_control.py "$exercise_dir/blocked"
target/release/model-workbench check "$exercise_dir/blocked/blocked.model" \
  --scenario fifo --property ConvergedWhenQuiescent
target/release/model-workbench quality "$exercise_dir/blocked/blocked.model" \
  "$exercise_dir/blocked/branch-coverage.json" > "$exercise_dir/blocked/quality.json"
```

The check still reports `holds`. The operator can send both commands,
but the queue cannot empty after publication. The quality command exits
with code 1 and reports `branch_missing`. Arm 0 was visited. The
completed search found no visit to arm 1, where convergence matters.
Read the
[branch probe reference](../reference.md#branch-coverage-probes) to
interpret a missing arm or an incomplete search.

## Run a check from the source

Choose **Open in the workbench** under the example below. The original
model opens with delivery enabled. Find these lines near the end of
**Model source**.

```text
check ConvergedWhenQuiescent in fifo
check ConvergedWhenQuiescent in reorderable
```

Click inside `reorderable` on the second line. Press **Alt+Enter** or choose
**Run ConvergedWhenQuiescent in reorderable** below the editor.
Look for **Violation found**. Choose **View witness** and press **Next**
four times. Expand **Full state** to see the unchanged intent alongside
the running release. Both messages arrived. Why is the device on V2
when the operator wants V1?

Choose **Source** and click inside `fifo` on the first line. Run that
check. Why does the verdict change even though the invariant stays the same?

Each line selects its own delivery policy. With `fifo`, the upgrade
must arrive before the rollback. Look for **Holds in this finite scope**
and the scenario `fifo`. **Ctrl+Enter** (or **⌘+Enter** on Mac)
runs the toolbar selection, which can differ from the line under the cursor.

Choose **Coverage** below the query controls. Choose **Check
coverage**, then
**Show condition in source**. Look for `Quiescent` on the left of
`implies`. Before moving the cursor, choose **Back to coverage** or
press **Alt+Enter**. You return to the same observation without running
the check again. Use **View result** to revisit the verdict.

Edit the delivery guard and check coverage again. Use **Open quality
report** to inspect a saved CLI result. If both reports point to the
same condition, **Back to coverage** returns to the report you came from.

```{workbench-examples} rollback
```

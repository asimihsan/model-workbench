# Task guides

- [Inspect a safety reduction before spending the search budget](#inspect-a-safety-reduction-before-spending-the-search-budget)
- [Check and replay a finite failure](#find-a-finite-failure)
- [Explain why another fairness policy excludes a loop](#explain-what-rules-out-a-counterexample)
- [Follow the same calls under another policy](#follow-a-failing-schedule-under-another-policy)
- [Check whether a progress trigger occurs](#check-model-quality)
- [Try dropping or weakening a fairness assumption](#try-one-fairness-relaxation-at-a-time)

Use the [reference](reference.md) to look up commands and report fields.
[What a model can tell you](foundations.md) explains how scope,
assumptions, and cutoffs affect the result.

## Search configurations before executions

Leave a finite constant unbound and declare `find instance`. Save a selected result with `--instance-out PATH`, then use `--instance PATH` for another compatible property. Structural generation defaults to `auto`; `generic` forces ordinal traversal, and `structured` requires an eligible constraint-aware plan.

See [Check whether publishing requires staging](structural-evidence.md)
for a worked example with the owned structural solver.

Use `--solver auto` with a single declared check to see the selected
solver and its evidence in the terminal.

For the commands below, [use the CLI from your checkout](getting-started.md#session-cli).

```sh
model-workbench check examples/structural-proof/publishing.model \
  --scenario S --property Valid --solver auto
```

Add `--json` for the current machine-readable report. An automatic
batch uses `check --all --solver auto`. Add `--json` for a machine-readable report.

## Compare execution strategies

`--execution auto` can construct a unique successor or a certified set of initial states directly. `--execution enumerate` retains the original valuation enumerator. This choice is independent of structural generation and representative coverage. Replay always validates the original predicates.

## Inspect a safety reduction before spending the search budget

For a quick example, open {workbench}`Fair Lock <fair-lock>`, select
`Weak` and `MutualExclusion`, then choose **Plan reduced search** under
**Coverage**. The planner explains why the `acquire` action prevents
reduction. **Run check** still works.

To run a supported example, open
{workbench}`Rollback <rollback>` and select `ConvergedWhenQuiescent` in
`fifo`. Under **Coverage**, choose **Run reduced check**. The invariant
holds for the six representatives.

Change the scenario to `reorderable`
and select the same invariant. The reduced check now finds a four-step
failure. Choose **Replay reduced counterexample** to open those steps
in the main results area. Only replay replaces the current result.

Each check has its own work allowance. A cutoff leaves the question open.

### Which reviewers can trade places?

Open {workbench}`Review receipt <review-receipt>`. An author needs a
reviewer to endorse a change. A receipt must name the same reviewer and
channel as the endorsement. Can you swap the reviewers without changing
the answer?

1. Under **Coverage**, choose **Run reduced check**. Expect nine
   representatives. There is one initial state and four possible endorsements,
   each with or without a receipt.
2. Expand **Group interchangeable identities**. Select `FirstReviewer`
   and `SecondReviewer` under `Reviewer`. Choose **Plan reduced search**.
   Look for the certified group. Planning checks the swap without testing
   the invariant.
3. Choose **Run reduced check** again. The invariant still holds. Expect
   five representatives because each channel now needs only one reviewer
   choice, before and after saving.
4. Include `Author` and plan again. Workbench declines the swap. The author
   marks an empty slot and cannot endorse a change. Clear the checkboxes
   to explore the identities separately.

An unsupported state layout is a different reason to decline. A set of
signers such as `Set<Person>` has no defined order. If your design allows
several signers, keep the set and use **Run check**. Replacing it with
one reviewer would change the question.

### Inspect a larger model from the CLI

You need to check an authorization policy in a model with several users
and roles. First ask Workbench whether it can group interchangeable
identities and omit state that cannot affect the selected guarantee.
From a checkout, generate the public Medium authorization model and
inspect its repaired policy using the native CLI.

```sh
sample_dir=$(mktemp -d)
python3 examples/authorization-scale/generate.py medium > "$sample_dir/authorization-medium.model"
model-workbench inspect-property "$sample_dir/authorization-medium.model" \
  --scenario Repaired --property AuthorizationSafe --explain-search \
  --symmetry-class User=U2,U3 --symmetry-class Role=Viewer,Role2,Role3 \
  --work-limit 500000000
```

The report lists `invitations` and `grants` as required. It omits
`delegated` and `reviewed` from the search keys for this particular
invariant. It certifies both requested classes. The inspection visits
no reachable states. To see how a planning cutoff looks, repeat the
inspection with `--analysis-work-limit 0`. Exit code 3 and the dependency
analysis message leave eligibility unresolved.

Use the flags from the ready report to run the actual check.

```sh
model-workbench check "$sample_dir/authorization-medium.model" \
  --scenario Repaired --property AuthorizationSafe --reduce-safety \
  --symmetry-class User=U2,U3 --symmetry-class Role=Viewer,Role2,Role3 \
  --work-limit 500000000
```

The check reports `holds` after exploring 4,145 representatives and
generating 18,695 named edges. These counts describe the reduced search.
The conclusion applies to the selected scenario, invariant, and finite
scope. If a reduced check finds a violation, save it with `--trace` and
[replay it against the original model](#find-a-finite-failure).

For an example where ordinary checking is appropriate, inspect Fair
Lock. The report gives exit code 2 and names the relational transition
`acquire` as the reason this reduction declines.

```sh
model-workbench inspect-property examples/fair-lock/fair_lock.model \
  --scenario Weak --property MutualExclusion --explain-search
model-workbench check examples/fair-lock/fair_lock.model \
  --scenario Weak --property MutualExclusion
```

The second command checks the original model and reports `holds` after
visiting eight labeled states. See the
[reduction reference](reference.md#certified-safety-reduction)
for the planning limits and JSON contract.

## Find a finite failure

Use `--trace PATH` on an invariant or reachability query. The checker preserves an existing destination file. Replay with `model-workbench replay MODEL TRACE` against the exact source bytes. See [artifact identity and replay](reference.md#artifacts) for what the checker validates.

Add `--explain-fairness` to a lasso replay to see where each grounded
rule is enabled and which changing state pairs satisfy it. A pair can
satisfy a rule even when replay prints another action for that step.
The explanation indexes source states from zero and replay steps from
one. Counts cover the whole loop. The display lists up to 32 rules and
128 positions per rule and marks each limit independently. Each
`disabled-by` row names the edge that moves a rule from enabled to
disabled, including the loop's closing edge.

Use `--explain-guards WORK` to inspect those destination states and see
the fairness explanation in the same replay.
For a direct update, the report describes a false guard or an update
that leaves the state unchanged. When it can locate the evaluated
false condition, it prints that condition from the model. `WORK`
bounds this extra diagnosis separately from the replay work limit.

## Draw a witness as a sequence diagram

Add `--mermaid PATH` to `check` or `replay` to write the witness as a Mermaid `sequenceDiagram`. Each step is a numbered message, followed by a note with what changed. A lasso's repeating part sits in a `loop` block, with a note where its obligation starts. A finite counterexample's last step is shaded and marked where the property breaks. A query without a witness writes nothing and says so on stderr.

The language does not say who takes a step, so by default every action is drawn from `Environment` to the model. A diagram style puts the model into words for a reader who has not seen it. Keep one as JSON beside the model; every field is optional:

```json
{
  "participants": ["Sender", "Network", "Receiver"],
  "actions": {
    "start": {"from": "Sender", "to": "Network", "label": "sends the request"},
    "dropAck": {"from": "Network", "to": "Network", "label": "loses the ack"},
    "receiveRequest": {"from": "Network", "to": "Receiver", "label": "delivers a request"}
  },
  "variables": {"effect": "applied"},
  "values": {"Repeated": "twice or more"},
  "scenarios": {"Broken": "the receiver does not deduplicate"},
  "properties": {"AtMostOnce": "the request is applied at most once"}
}
```

`label` replaces `{name}` with the argument `name`. `variables` chooses which changes the notes show, and under what words; with none listed, every change is shown. `values` names atoms. `scenarios` and `properties` explain the selection at the top and where the property breaks.

```sh
model-workbench check examples/retry-ack/retry_ack.model --scenario Broken --property AtMostOnce \
  --mermaid broken.mmd --diagram-style retry.style.json \
  --caption "Without deduplication a lost ack makes the retry apply twice"
```

`--lane ACTION=FROM:TO` overrides one action's participants without a style file, once per action, and a participant name cannot contain `:`. Style or lane actions that no step of the witness takes are reported on stderr, as are style variables the model does not have, which catches a misspelt name. A `{name}` in a label that no argument matches is left as written. Without a style, the default diagram omits the scenario's bindings; `--diagram-detail full` shows them, with the whole initial state and every change, for debugging.

The diagram depends only on the witness, the selection, the configuration and these options, so it can be checked in and compared. A diagram is a view, not an artifact: it carries no source digest and cannot be replayed. Like `--trace`, the command keeps an existing file and then exits with status 2, after printing its report. Render with any Mermaid renderer, such as mermaid-cli's `mmdc -i broken.mmd -o broken.svg`.

## Model "no value, or a value" with a payload enum

Write the shape once, and let `match` read the payload only where it exists:

```text
enum Bookmark { Blank, Saved(Page) }
var mark: Bookmark

fn behindMark(): Set<Job> = match mark {
  Blank => {},
  Saved(p) => if p == Cover then {} else if p == One then {Poster} else {Poster, Map}
}
```

The Print Shop keeps a page only in the `Saved` variant. Every `match` must handle all variants.

## Compare policies as differences from a baseline

Declare shared bindings in a baseline scenario. Then override the setting a new policy changes:

```text
scenario RoutineInspection extends ReadThrough {
  bind inspectLedger = true
  assume FairInspection: weak_fair(inspect())
}
```

The bound value replaces the inherited one. Fairness assumptions accumulate,
so this variant keeps the warmup and bell assumptions and adds fair inspection.

Use an optional label such as `FairInspection` to identify an assumption when
inspecting its grounded obligations. Labels must be unique across a scenario and
its ancestors. Two unrelated scenarios can reuse a label. The checker applies
the same fairness rule with or without the label.

(explain-what-rules-out-a-counterexample)=
### Explain what rules out a counterexample

Run a directional fairness contrast between two declared temporal checks with
the same ordered scope and fixed bindings.

```sh
model-workbench contrast examples/fair-lock/fair_lock.model \
  --property NoStarvation --baseline Weak --alternative Strong
```

The command verifies the baseline counterexample and assesses its repeating
loop under the alternative's fairness rules. A blocker row gives the action
and arguments, the number of loop states with a changing successor, and the
number of changing loop steps that satisfy the rule. The independent
alternative check can still find a different failure. When it does, the report
shows that witness after verifying it separately.

For scenarios with free constants, use `--instance PATH` with a saved
configuration. The ordered scope and complete binding assignment must fit both
scenarios, including their fixed bindings. Pinned checks omit declared expectations.

Use `--baseline-trace PATH` to analyze a particular temporal counterexample.
The command strictly replays the saved trace against the same source, baseline
scenario, property, and configuration, then independently checks the alternative.
For a configuration with free constants, also pass its saved `--instance`.

Use `--work-limit N` to bound the combined analysis. A completed comparison
exits with status 0, including when a side violates the property. An input or
execution error exits with status 2. A cutoff exits with status 3 and keeps
the findings completed before the cutoff.

Use `--json` for one `model-workbench/contrast/v1` document. The request
records direction, the source digest, the requested instance, and whether the
baseline comes from search or a supplied trace. Each side records its search
status, result, replay, and inspected assumptions. A supplied baseline has a
null result and a verified replay when validation succeeds.
If preflight fails, both sides are null and the diagnostic is included.

The stage list records status and work in execution order. Work values are
decimal strings. A null charge on a failed or interrupted stage makes the
total a lower bound. Results reached before a cutoff remain available.
Fairness differences index the two sides' own obligation lists. Assessment
rows retain exact counts, with explicit omissions for capped position samples.
An excluded lasso has disposition `excluded_by_fairness`.
Positions index witness states starting at zero. JSON uses the same exit
codes as the text report.

Pass `--trace-dir DIR` to save verified traces as `01-baseline.trace.json`
and `02-alternative.trace.json`. The command preserves a supplied baseline's
original bytes and gives each saved file's relative name and SHA-256 digest.
Use `model-workbench replay MODEL TRACE` with the original model to validate
either file independently. Existing files keep their contents. A save error
exits 2 and leaves any other saved evidence in place.

(rollback-policy-contrast)=
(follow-a-failing-schedule-under-another-policy)=
### Follow a failing schedule under another policy

```sh
model-workbench contrast examples/rollback/rollback.model --mode behavior \
  --property ConvergedWhenQuiescent --baseline reorderable --alternative fifo
```

Behavior mode follows the verified baseline's calls under the alternative's
fixed bindings. In Rollback, the FIFO policy blocks `deliver(RollbackCommand)`
at call 3, which leaves state 2 as the last observed state. The alternative
also gets its own exhaustive check. Reports show the first changed state,
the first difference in invariant truth, and any violation reached before
the path stopped. Use `--baseline-trace` to select a saved invariant failure.

{workbench}`Open Rollback <rollback>` and select `ConvergedWhenQuiescent`
in `reorderable`. Open **Compare two scenarios**. Choose **Behavior**
and set **Alternative scenario** to `fifo`.
Select `pending` and `running` under **Compare state variables**, then
choose **Compare scenarios**. Both values agree at the first three states.
The blocked call leaves two scheduled states unexamined. If a variable
differs, select its first difference to inspect both values at that step.

On the command line, repeat `--observe VARIABLE` to compare up to 16 specific state variables.
The report counts each variable's differences across the aligned states,
including the initial state, and identifies its first difference. It also
records whether the last compared state differs, so a later return to
equal values does not erase an earlier change.

Compare
`compared_states` with `scheduled_states` to see whether the analysis
covered the entire recorded schedule. A blocked call supplies no
destination to compare, and equal values on this schedule do not establish
that the policies agree on every execution.

For a temporal property, behavior mode follows the prefix and one loop
traversal. It reports whether the projected loop closes, whether the
recorded trigger holds, and the first observed response. If the loop closes,
the checker evaluates the alternative's fairness rules on the new state
pairs. In Museum Directory, the snapshot-position policy enables
`applyTail()` at a point where the original policy could continue stuttering.

The [delivery policy tutorial](delivery-policy-tutorial.md) shows two
alternatives that exclude the same loop. One holds, while the other
has a different counterexample you can replay.

### Draw one behavioral contrast

Use `--mermaid` with one alternative to draw the verified baseline
schedule and annotate the first difference. The diagram shows where the
alternative blocks a call or reaches a different state. Read the
independent verdicts in the command output to see whether the property
holds in each scenario.

```sh
model-workbench contrast examples/rollback/rollback.model \
  --mode behavior --property ConvergedWhenQuiescent \
  --baseline reorderable --alternative fifo --mermaid rollback-comparison.mmd
```

Choose an unused destination. Use `--caption`, `--diagram-style`, or
`--lane` to give the diagram the words and participants your readers use.

### Compare one counterexample with several policies

Repeat `--alternative` in behavior mode to compare up to 16 policies.
After finding a baseline failure, Workbench replays those same trace bytes
for each remaining comparison. Each policy still receives an independent
check. The batch shares a work limit. If a stage exhausts it, later rows
may remain unstarted. JSON output uses `model-workbench/contrast-batch/v1`
and keeps each comparison's assessment and independent verdict.

Check the changed bindings alongside the first blocked call. If one policy
disables an action used by the trace, the blocked call may come from that
setting. Compare policies that differ in one binding to isolate its effect.

Use `--ad-hoc` in behavior mode when either scenario lacks the chosen
check. Workbench adds only missing checks to a derived source and keeps any
existing expectations. When saving traces, also pass `--derived-model PATH`.
Replay the saved trace against that derived source. A batch saves each
row's evidence in its numbered subdirectory under `--trace-dir`.


(distinguish-failures)=
### Find a failure that only one policy allows

A clerk signs for a parcel and closes the delivery for both parcels.
The old rule blocks signing if either parcel is wet. Does removing that
guard introduce a failure? Both versions can lose a torn parcel, so
the first counterexample alone can miss the difference.

```sh
model=examples/parcel-signature/two_reasons.model
model-workbench contrast "$model" --property NothingLost \
  --baseline New --alternative Old --mode behavior
traces=$(mktemp -d)
model-workbench contrast "$model" --property NothingLost \
  --baseline New --alternative Old --mode distinguish --trace-dir "$traces"
model-workbench replay "$model" "$traces/01-baseline.trace.json"
```

The first command finds a tear that defeats both policies. The second
finds a different three-call execution. One parcel gets wet, the clerk
takes the other, then signs for it. The old guard blocks the signature.
The independent check still finds a violation under the old policy.
Restoring the guard prevents this loss but leaves the tear unresolved.

Reverse the question to look for losses that only the old policy permits.

```sh
model-workbench contrast "$model" --property NothingLost \
  --baseline Old --alternative New --mode distinguish
```

This search exhausts the reachable pairs. It finds no distinguishing
first failure in that direction. Neither policy keeps every parcel safe.
See the [report contract](reference.md#distinguishing-schedules) for the
supported models and how to interpret a cutoff.

(check-model-quality)=
## Check model quality

`model-workbench quality MODEL MANIFEST` reports whether a temporal trigger
occurs, whether a declared fault target is reachable, and whether a verified
witness contains required named calls. Start with the Print Shop's
manifest to see how many job bindings can actually wait to be printed.

```sh
model-workbench quality examples/print-shop/print_shop.model \
  examples/print-shop/quality.json
```

The report records two pending bindings in `RoutineInspection`, one for
each job. A binding is pending if a reachable state satisfies the
trigger while the response is false. See the [quality report fields](reference.md#model-quality-reports)
for how the checker records incomplete evidence.

To make both jobs' coverage a requirement, run the companion manifest.

```sh
model-workbench quality examples/print-shop/print_shop.model \
  examples/print-shop/progress-coverage.json
```

The expectation requires `AllOrdersPrinted` to hold and a reachable
waiting state for each of the two jobs. To see the distinction, copy the
model and change the trigger in `AllOrdersPrinted` from `j in orders()`
to `j == Poster and j in orders()`. The ordinary check still holds in
`RoutineInspection`. Run the same quality manifest against the copy. It
reports an unmet expectation because Map never triggers the guarantee.
This exercise catches one missing obligation. A separate fault control
can test whether the property detects a broken inspection policy.

Use a `holds_with_entity_pending` expectation when one quantified entity
selects the entry of a state map in both the trigger and the response.
List the complete typed population and the map's pending and completed
values. Workbench checks that both comparisons use the bound entity to
look up the map entry. The property must hold and every binding must
have at least one pending state. Other temporal expression shapes
produce an unsupported-projection diagnostic. A cutoff leaves the
expectation unresolved.

The [Fair Lock example](https://github.com/asimihsan/model-workbench/tree/main/examples/fair-lock)
compares this expectation with a named acquisition fault. Its
duplicate-Alice property satisfies the count but fails the map projection.

Use an actions probe (`"probe": {"kind": "actions"}`) on a declared
behavioral or temporal query to inspect reachable named actions in its
scenario. The probe counts every legal named edge, including edges that
keep the same state. The changing count includes only edges whose
destination differs from the source. A partial scan can establish that
an action changes state. A disabled or enabled-without-change finding
requires a completed scan.
Read the finding on each row in `action_activity`. The general finding field
stays `unknown` because this probe reports multiple actions.

The manifest lists the checks to run. The following probe asks whether
the modeled crash-before-acknowledgement condition can arise in Durable Inbox.

```json
{
  "schema": "model-workbench/quality-probes/v1",
  "probes": [
    {
      "id": "crash-boundary",
      "scenario": "Safe",
      "property": "CrashBeforeAck",
      "probe": { "kind": "fault" }
    }
  ]
}
```

Use `"kind": "trigger"` for a declared temporal check. A witness probe uses
`"kind": "witness"`, a `trace` path, and a `required` array of action names
and typed `arguments`. An optional `instance` path pins a probe. These
paths are relative to the manifest. The report identifies the scope and
evidence behind each finding. A missing call applies only to that witness.

### See progress triggers during an ordinary check

```sh
model-workbench check crates/workbench/tests/fixtures/quiet_check.model --all --quality
```

The property in `NeverStarts` holds, and the quality row reports an absent
trigger. The review line says that response 1 was never triggered.
The model never starts the device, so there is no pending request to
resolve. In `StartsWithoutRule`, the device can start and the property
fails. A trigger satisfied immediately still counts as exercised. The quality rows summarize the temporal check's own trigger scan.
They leave the verification verdict and its work allowance unchanged.
Use an explicit quality manifest to enforce a coverage expectation in CI.

### Check whether a passing model exercised a failure

(check-an-early-drop-in-the-browser)=
#### Check an early drop in the browser

Your laptop must finish uploading a backup. A connection drop can
interrupt the upload. Does a passing progress check tell you whether
the design handles that interruption?

{workbench}`Open the original backup design <backup-upload>`.
Workbench selects `Standard` and `BackupFinishes`. If loading the choices
times out, choose **Retry loading choices**. Your edits stay in the browser.
The work limit applies to checking the model, so changing it won't help
load the choices.

Choose **Run check**.
The check holds.

In the result, choose **Check whether a fault can happen before
completion**. Keep this guide open and switch back to the **Backup ·
original** tab. Before reading the guard on `connectionDrops()`, predict
whether the connection can drop before the upload finishes.

Choose **Inspect response coverage**, then **Check coverage**.
Find `connectionDrops`. It ran once, but never while the upload was
pending. The design passed without facing the interruption. To see
why, check the order of events in a witness.

In **Model source**, place the cursor just before the model's final
`}` and insert these lines above it. They ask whether each state is
reachable without changing the design. After your first edit, the
tab title changes to **Your model**.

```text
  predicate EarlyDrop = disconnected and not uploaded
  predicate LateDrop = disconnected and uploaded
  find reachable EarlyDrop in Standard
  find reachable LateDrop in Standard
```

Choose **Refresh choices**, select `EarlyDrop` under **Property**, and
choose **Run check**. The state is unreachable. Now select `LateDrop`
and run it. In the witness, choose **Next** twice or enter `2` in **State** and press Tab. The
upload finished first. The passing check never exercised a drop during
upload.

Select `EarlyDrop` again. Open **Advanced search options** and set
**Work limit** to `1`, then run the check. `EarlyDrop` remains unresolved at this limit.
**Exhaustive** names the search method. The cutoff means it stopped
early. Only the completed search established that the state was
unreachable. Restore **Work limit** to `5000000` before you continue.

In the editor, change the `connectionDrops()` guard from
`uploaded and not disconnected` to `not uploaded and not disconnected`.
Choose **Refresh choices** and run `EarlyDrop` and `BackupFinishes` again.
The early drop is reachable and the progress check now finds a
violation. Choose **Go to loop start**. The upload is still incomplete
and the connection stays down. Weak fairness of `upload()` cannot make
it run while its guard is false.

Choose **Verify by replay** beside the witness. Look for **Replay
verified**. Workbench checked that this execution follows the model.
The violation and state 1 stay visible for comparison.

Switch to the guide tab and {workbench}`open the repair <backup-reconnect>`.
The repair opens in that tab as **Backup · reconnect**. Keep **Your
model** open with the failing execution.
Both models have the same name. Only the repair offers
`RecoveredAndUploaded` under **Property**.

This version permits one drop and assumes weak fairness for reconnection
and upload. Run `BackupFinishes` and then `RecoveredAndUploaded`. The guarantee holds. In the reachability
witness, choose **Next** three times or enter `3` in **State** and press Tab to see the last action.
The witness shows `connectionDrops()`, `reconnect()`, then `upload()`.
The witness confirms that this model exercises recovery. The progress
result covers the declared scope, including its one-drop limit and
scheduling assumptions.

For offline use, download {download}`the backup model <backup-upload.model>`
and {download}`the reconnect model <backup-reconnect.model>`.

Try a different design. [Can one payment buy two fares?](top-up.md)
asks you to identify the missing outcome yourself.

(garden-cli)=
#### Compare passing scenarios and grouped faults with the CLI

The garden model promises that a bed eventually gets watered. A shed
provides tools and hail blocks watering. Before running the checks,
predict whether the passing scenario ever sees hail.
[Try the timing experiment in your browser](garden-tutorial.md)
or run the checks below.

```sh
model-workbench check examples/outcome-inventory/garden.model --all --quality
```

The shed-only scenario holds. In the cross-scenario summary,
`hailFalls` has `coverage=only_failing observed_failing_in=HailWithShed`.
Read that scenario's row. It reports `while_pending=observed` for hail, and the
guarantee fails when the gardener fetches the tools and hail prevents
watering.

Copy the garden model to `late-hail.model`. Add `watered and` to the
start of the `hailFalls` guard and change the `HailWithShed` check to
`expect holds`. Predict whether hail can still occur and whether it can
occur while watering is owed.

```sh
model-workbench check late-hail.model --scenario HailWithShed \
  --property BedIsWatered --quality --work-limit 100000
```

Now the guarantee holds and the action still has `status=changing`.
Its pending-response row says `while_pending=absent` and
`outside_pending_only=true`. In this model, the guard means
watering must already be complete. Give the checker no search work.

```sh
status=0
model-workbench check late-hail.model --scenario HailWithShed \
  --property BedIsWatered --quality --work-limit 0 || status=$?
test "$status" -eq 3
```

The cutoff leaves the pending-action question unresolved. An unknown
result gives you no evidence that hail was absent.

Next, consider the service desk. A clerk can proceed after either
recording service or issuing a receipt, and an attempt consumes a
replacement key. Predict what happens when the attempt loses one or
both effects under each policy.

```sh
traces=$(mktemp -d)
status=0
model-workbench sensitivity examples/outcome-inventory/grouped_effects.model \
  --scenario TryFirst --scenario Flexible --property NextCustomerServed \
  --mutate-effects --trace-dir "$traces" || status=$?
test "$status" -eq 1
```

Both policies hold at baseline and after either single loss. The
joint loss violates progress in `TryFirst`, so the command exits 1.
`Flexible` still holds.
Replay the saved derived model and trace printed in the report.

```sh
model-workbench replay "$traces/007.model" "$traces/007-000.trace.json" \
  --explain-fairness
```

The execution keeps receiving and consuming fitting keys while both
records remain false. The restrictive policy can defer only when the
key is absent, so the deferral action is never continuously enabled
throughout the loop. Weak fairness permits the failure. The exercise
establishes what can happen if the modeled effects are lost. Whether
the real service can lose both effects requires implementation evidence.

The model also has switches for each loss. Compare the policies under
the same four settings without changing the action definitions.

```sh
event_traces=$(mktemp -d)
status=0
model-workbench sensitivity examples/outcome-inventory/grouped_effects.model \
  --scenario TryFirst --scenario Flexible --property NextCustomerServed \
  --events loseServiceRecord,loseReceipt \
  --work-limit 5000000 --cell-work-limit 100000 --trace-dir "$event_traces" || status=$?
test "$status" -eq 1
model-workbench replay "$event_traces/007.model" "$event_traces/007-000.trace.json"
```

Look for `4 matched settings, 0 unresolved`. Both policies hold in three
settings. Only `TryFirst` fails with both switches on. Check the bindings
in this replay. Both loss switches are true, so each attempt consumes
the fitting key without recording service or issuing a receipt. The two
experiments use the same filenames for different models. Keep each
trace with its own model.

(find-an-undeclared-check-in-a-scenario)=
### Find an undeclared check in a scenario

Copy the original `garden.model` to `partial-garden.model`. Replace
`check BedIsWatered in HailWithShed expect violation` with these lines.

```text
invariant WaterNeedsTools = watered implies tools
check WaterNeedsTools in HailWithShed expect holds
```

Compare the watering guarantee in the three scenarios. Each scenario
filter must match a selected declaration. Include the tools check to keep
`HailWithShed` in the selection.

```sh
model-workbench check partial-garden.model --all --quality \
  --scenario Shed --scenario NoShed --scenario HailWithShed \
  --property BedIsWatered --property WaterNeedsTools
```

The `BedIsWatered` summary names `HailWithShed` under
`undeclared checks` and reports `hailFalls` coverage as `unknown`.
The tools check passed. That scenario had no watering guarantee check.
Select only `BedIsWatered` with all three scenario filters and the
command exits 2 because `HailWithShed` matches no selected declaration.

```sh
status=0
model-workbench check partial-garden.model --all --quality \
  --scenario Shed --scenario NoShed --scenario HailWithShed \
  --property BedIsWatered || status=$?
test "$status" -eq 2
```

To verify watering in that scenario, restore its original check.

(review-a-progress-repair)=
### Review what a progress repair changes

The grouped-effect exercise shows why deferring an attempt can matter.
Use the separate service-desk closure model to check what the deferral
policy changes when both policies can also fail by closing the desk.

Run these blocks in the same shell from the repository root with Model
Workbench on your path. Keep the copied source with its reports and traces.

```sh
evidence=$(mktemp -d)
model="$evidence/service_desk_closure.model"
cp examples/outcome-inventory/service_desk_closure.model "$model"
model-workbench --version > "$evidence/cli-version.txt"
model-workbench contrast "$model" --mode behavior --property NextCustomerServed \
  --baseline TryFirst --alternative Flexible --work-limit 5000000 \
  --json > "$evidence/shared-closure.json"
```

The first comparison follows the closure loop. Both policies permit
that execution and both independently violate the progress property.
In `shared-closure.json`, look for `assessment.disposition` set to
`survives` and a `violation` verdict on each side. Search for a loop
that distinguishes them.

```sh
model-workbench contrast "$model" --mode distinguish-temporal \
  --property NextCustomerServed --baseline TryFirst --alternative Flexible \
  --work-limit 5000000 --prefix-limit 1 --loop-limit 2 \
  --trace-dir "$evidence/distinction" --json > "$evidence/distinction.json"
model-workbench replay "$model" "$evidence/distinction/01-baseline.trace.json"
model-workbench replay "$model" "$evidence/distinction/02-alternative.trace.json"
```

In `TryFirst`, the retry loop alternates receiving and trying an
unusable key. Deferral is disabled in the middle of each attempt.
In `Flexible`, deferral stays enabled throughout the same loop, so
weak fairness excludes it. The alternative's own replay shows closure.
In `distinction.json`, `result.status` is `distinguished` and
`result.verification.assessment.disposition` is `excluded_by_fairness`.
The design decision is to allow deferral during attempts and examine
closure separately before claiming that service is guaranteed.

Try the same search with no retained values. It exits 3 and leaves
the distinction unresolved. The saved `result.status` is `cutoff`.

```sh
status=0
model-workbench contrast "$model" --mode distinguish-temporal \
  --property NextCustomerServed --baseline TryFirst --alternative Flexible \
  --work-limit 5000000 --prefix-limit 1 --loop-limit 2 --value-limit 0 \
  --json > "$evidence/distinction-cutoff.json" || status=$?
test "$status" -eq 3
```

Generate a review inventory for the two declared checks and attach the
distinguishing comparison. Workbench repeats the search within the
allowances recorded in the comparison. Pass the same attachment to
each review command.

```sh
comparison="$evidence/distinction.json"
model-workbench review inventory "$model" --temporal-comparison "$comparison" \
  > "$evidence/inventory.json"
model-workbench review draft "$model" "$evidence/inventory.json" \
  --temporal-comparison "$comparison" > "$evidence/review.md"
```

Keep the inventory digest in the draft. Explain that closure can block
the customer in both scenarios. Cite the third finding when you
explain why fairness excludes the retry loop in `Flexible` while the
independent check still finds a closure failure. Replace each pending
marker with a citation next to its explanation.

```markdown
<!-- workbench-cite: 1 -->
<!-- workbench-cite: 2 -->
<!-- workbench-cite: 3 -->
```

```sh
model-workbench review verify "$model" "$evidence/inventory.json" "$evidence/review.md" \
  --temporal-comparison "$comparison"
```

Verification first checks the inventory identity and that the review
accounts for every entry. It then reproduces the declared checks,
replay evidence, and attached comparison. Verify a modified copy
against the same inventory to see how a source change invalidates
its evidence.

```sh
cp "$model" "$evidence/changed.model"
printf '\n// Changed after review\n' >> "$evidence/changed.model"
status=0
model-workbench review verify "$evidence/changed.model" \
  "$evidence/inventory.json" "$evidence/review.md" --temporal-comparison "$comparison" || status=$?
test "$status" -eq 2
```

The command exits 2 and identifies the different source. Include the
shared-closure report as supporting material so the reviewer can see
both loops. If you attach `distinction-cutoff.json` as a second
temporal comparison, the new inventory, draft and verification exit 3
even after the citations are complete. The attached search is still
inconclusive. The reviewer checks that the prose reflects these results.

### Review selected checks in a large model

Use `--scenario` or `--property` to keep a review focused on the
declared checks that support the decision. Repeat a filter to select
several names. Use the same scenario list and property list, in the
same order, for `inventory`, `draft`, and `verify`.

```sh
model-workbench review inventory "$model" --scenario TryFirst \
  --temporal-comparison "$comparison" > "$evidence/selected.json"
model-workbench review draft "$model" "$evidence/selected.json" \
  --scenario TryFirst --temporal-comparison "$comparison" > "$evidence/selected.md"
```

The draft identifies how many declared checks are in scope. It also
reports requested combinations without a declared check. Account for
the selected check and the comparison, then verify with the same
filters and attachment.

```sh
model-workbench review verify "$model" "$evidence/selected.json" \
  "$evidence/selected.md" --scenario TryFirst --temporal-comparison "$comparison"
```

The filtered inventory preserves declaration order and includes the
complete declaration list so another reader can see what was selected.
Declaration filters apply to checks. Workbench also reproduces each
attachment you explicitly include.

### Find an unexercised entity in a response

```sh
model-workbench check examples/fair-lock/coverage-controls.model \
  --scenario Strong --property AliceOnly --quality
```

`AliceOnly` holds. The quality report shows that `Client.bob` never
triggered the response. Check `NoStarvation` in the same scenario to
exercise both clients. For one complete configuration, the report can
show up to 16 absent bindings from single-atom response quantifiers.
The response counts still cover all completed scans.

Coverage describes the actual predicate. If a model uses `phase[alice]`
for every binding, every binding can appear exercised. Use the
[entity projection check](reference.md#model-quality-reports) to verify
that the predicate reads each entity's own state.

### See which invariant conditions were exercised

```sh
model-workbench check examples/rollback/rollback.model \
  --scenario fifo --property ConvergedWhenQuiescent --quality
```

Use `--all --quality` to review several declared properties together.
Quality observations use exhaustive checking and text output. Find the
implication in the quality row for `ConvergedWhenQuiescent` in `fifo`.
Its antecedent is true once both deployment commands have been
delivered. With ordinary delivery, the checker observes both values.
If you block delivery as in the [Rollback example](models/rollback.md#block-delivery-and-check-again),
the invariant still holds. The review line identifies the implication
whose antecedent was never true. If a surrounding expression skips an
entire implication, the line says the implication was never evaluated.

Two further examples illustrate how little the verdict alone can tell you:

- In Tombstone Repair, block `deleteKey`. The checker cannot exercise the
  guarantee that a deletion survives repair.
- In Retry Backlog, make `serve` leave `completed` unchanged. The worker
  still takes requests out of the queue, and completion never occurs.
  `CompletionRequiresAdmission` holds even though its antecedent is absent.

To investigate which state fields and actions could affect a guarantee,
use [property influence](reference.md#inspect-property-reads-and-influence)
as a separate check. Action coverage describes observed activity. A
disabled action and an unexercised condition can occur together without
establishing causation.

The quality rows identify conditionals, matches, and implications by byte
range in the invariant body. An arm is absent only after complete labeled
exploration. If checking stops early, an arm the checker did not enter is
unknown. A folded operand can make observation unsupported. Use a manifest
to turn an important observation into a CI requirement.

The action rows count named transitions from the same search. In the
blocked-delivery model, `deliver` has no observed transition. A complete
labeled check reports it as disabled. A cutoff leaves its activity unknown.
An explicit action that returns to the same state counts as a named transition.
The implicit step that waits in place has no action name and does not count.
The counts use transitions the exhaustive check already pays to explore.
Compared with `--solver exhaustive`, the quality view keeps the same work
limit and stopping point.

### Require an invariant branch in CI

Use a source-bound branch manifest when a safety property depends on a
condition that the model should exercise. Branch probes explore the scenario
without an instance pin. Try the Rollback probe from the repository root.

```sh
model-workbench quality examples/rollback/rollback.model \
  examples/rollback/branch-coverage.json
```

Run the same command in your test job and use its exit code. Exit 1 means an expectation failed, exit 2 means
an error, and exit 3 means the available work did not settle a probe.
The [Rollback example](models/rollback.md#block-delivery-and-check-again)
includes a working manifest and a fault that blocks delivery.

A visited arm shows that the checker entered it. In a log that grows one
entry at a time, a guarantee about a full log can be exercised and still
miss a failure when the first entry gets stranded. Add a separate progress
guarantee for every appended entry, then disable retry on a partially full
log to check that the new guarantee catches the fault.

When the model changes, select the full expression again and update its
byte range and source digest in the manifest. The
[probe reference](reference.md#branch-coverage-probes) defines the arm
indices for conditionals, matches, and implications.

## Check that recovery happened on the requested page

A photo gallery restores missing previews from a paged backup. A
thumbnail can also arrive in a snapshot. How can you tell whether the
gallery restored the missing photo in the same transaction that requested
it?

Run the [gallery model](https://github.com/asimihsan/model-workbench/blob/main/examples/event-recovery/page_recovery.model)
from the repository root.

```sh
model=examples/event-recovery/page_recovery.model
model-workbench check "$model" --all
```

All six scenarios can lose the Lake preview. All six can display it.
Those checks can use different executions. In the Disabled scenario,
a snapshot can display Lake even though the restore action never runs.

Follow one execution instead. The model records a request only while Lake
is missing. Closing a page clears the request. Only a restore of Lake
that makes it visible while that request is outstanding sets `restored`.
The observer fields never enable or disable application actions.

```sh
traces=$(mktemp -d)
model-workbench check "$model" --scenario Working \
  --property RestoredOnRequestedPage --trace "$traces/gallery.json"
model-workbench replay "$model" "$traces/gallery.json"
model-workbench check "$model" --scenario SeparatePages \
  --property RestoredOnRequestedPage
```

The working trace loses the preview, requests Lake and restores Lake.
In SeparatePages, requests happen before the first page closes and
restores happen afterward. The stronger goal is unreachable. Try removing
the line `requested := false` from `closePage` in a copy and rerun the
last check against that copy. The goal now appears reachable because
the observer carried a stale request across a transaction boundary.
The declared expectation catches the mistake.

A replay demonstrates one possible recovery. To conclude that recovery
is impossible in a scenario, the search must finish. To establish that
every request eventually succeeds, check a progress property separately.

## Compare removing safeguards

Suppose a device copies a numbered log. Notifications can be lost, so the
device also asks for missing entries on a timer. To see what the timer
contributes, check the same properties with and without that safeguard.

```sh
mkdir sensitivity-evidence
model-workbench sensitivity crates/workbench/tests/fixtures/device_log.model \
  --scenario Proposed --rules asksOnTimer \
  --property Arrives --property NothingSkipped \
  --work-limit 10000000 --trace-dir sensitivity-evidence --json
```

The baseline holds for both properties. Removing the timer can leave the
device waiting even after the log fills. The model still forbids advancing
past an entry that was never stored. Replay the progress counterexample
against the derived setting.

```sh
model-workbench replay sensitivity-evidence/001.model \
  sensitivity-evidence/001-000.trace.json
```

Check whether a safeguard matters only in combination with another.

```sh
mkdir pair-evidence
model-workbench sensitivity crates/workbench/tests/fixtures/device_log.model \
  --scenario Proposed --rules onlyForward,answerNamesBase --pairs \
  --property NeverBack --work-limit 100000000 --cell-work-limit 10000000 \
  --trace-dir pair-evidence
```

The baseline and both single removals hold. Removing both safeguards
lets the device move its log position backward. The command labels this
a joint violation and lists the four results for `NeverBack` in
`Proposed`. Follow the model and trace paths on the violating row to
replay the pair.

A masked violation is a different result. A single removal exposes a
failure, and removing both rules makes the check hold. Read the
counterexamples from the failing single removals. The holding pair may
have removed the conditions needed to expose the defect. A report can
identify an interaction even if the counterexample replay runs out of
work. Only a verified, saved counterexample has replay paths.

```sh
model-workbench replay pair-evidence/003.model pair-evidence/003-000.trace.json
```

Repeat `--scenario` to compare environments under the same removal.

```sh
model-workbench sensitivity crates/workbench/tests/fixtures/device_log.model \
  --scenario Rival --scenario RivalGreeted --rules asksOnStart \
  --property Arrives --work-limit 100000000 --cell-work-limit 10000000
```

Removing the start-time request breaks progress in `Rival`. The start-time
notification in `RivalGreeted` covers that case within the declared scope.
Use the two rows for each environment to distinguish a baseline defect
from a failure introduced by the removal. Each sensitivity command in this example
returns exit 1 because it finds a violation.

### Find alternative sufficient safeguards

When pair comparisons leave several possible designs, use subset mode
to examine every combination of a small rule set. For the Device Log,
compare the timer, reply identity, and forward-only cursor guard.

```sh
mkdir subset-evidence
model-workbench sensitivity crates/workbench/tests/fixtures/device_log.model \
  --scenario Proposed --rules asksOnTimer,answerNamesBase,onlyForward \
  --subsets --property Arrives --property NeverBack \
  --work-limit 100000000 --cell-work-limit 10000000 \
  --trace-dir subset-evidence
```

Read the enabled safeguards in each minimal sufficient result. Check
the guarantee rows for triggers that were never observed. A maximal
failing result points to a checked counterexample. It demonstrates
what can go wrong with that particular set of safeguards under the
specified assumptions. Replay it with the model and trace paths shown
under the failing policy.

## Share release names between models

A release is a version of your software that a device can run. An upgrade
installs a newer version. A rollback returns the device to an earlier
version. If you study those operations in two models, both can use the
same list of release names.

The bundle in `examples/rollback/releases.bundle.json` defines that list
once. Resolve each entry into a standalone model before checking it.

### Can you reuse a trace after adding a release?

Choose an operation. The browser checks the original model and replays
its failure. Then it adds `V3` to the shared list without changing the
operation. Predict whether the old trace will replay and whether the
same failure is still possible.

```{raw} html
<section id="bundle-lab" aria-label="Try changing the shared release list" hidden>
  <div class="fence-controls">
    <button type="button" data-entry="deployment">Try an upgrade</button>
    <button type="button" data-entry="rollback">Try a rollback</button>
    <button type="button" id="bundle-stop" hidden>Cancel</button>
    <span role="status"></span>
  </div>
  <div id="bundle-detail" tabindex="-1" hidden></div>
</section>
```

### Resolve both models from the command line

```sh
bundle=examples/rollback/releases.bundle.json
model-workbench bundle "$bundle" deployment > deployment.model
model-workbench bundle "$bundle" rollback > rollback.model
model-workbench check deployment.model --scenario Small --property StaysAtV1
model-workbench check rollback.model --scenario Small --property StaysAtV2
```

Each check finds one command that changes the running release. These small
checks exercise the shared enum. For a model that asks whether a delayed
upgrade can undo a rollback, see the [Rollback walkthrough](models/rollback.md).

Add a version to the shared enum and resolve both entries again. A trace
saved from the previous expansion must be checked against that exact old
source. Keep the generated model with the trace when you save evidence.

## Check what a smaller model preserves

The Device Log model records how a device downloads and stores entries.
Its smaller model, Log In Short, tracks only the head of the log and the
device's position. Before relying on the smaller model, check whether it
can represent the detailed model's steps and detect the same safety failures.

```sh
fixtures=crates/workbench/tests/fixtures
mkdir refinement-evidence
model-workbench refine "$fixtures/device_log.model" \
  "$fixtures/log_in_short.model" "$fixtures/log_refinement.json" \
  --scenario PositionFirst --property NothingSkipped \
  --abstract-scenario Fair --abstract-property NeverAhead \
  --work-limit 100000000 --evidence-dir refinement-evidence
```

The command exits 1. Every step has an explanation in the smaller model,
but 37 reachable
states violate `NothingSkipped` while their projected states satisfy
`NeverAhead`. The saved prefix shows how advancing the position before
storing an entry hides the failure. Replay verifies the five-step example.

```sh
model-workbench replay-refinement "$fixtures/device_log.model" \
  "$fixtures/log_in_short.model" refinement-evidence/safety.refinement.json
```

Repeat the check with `--scenario Proposed` to see the mapping satisfy all
three obligations in that scenario. See the
[refinement reference](reference.md#bounded-refinement) for the scope of
the result.

### Check which inbox guarantees survive a projection

Durable Inbox applies each request and saves a marker to recognize retries.
`Forgotten` loses that marker on restart. It can apply the same request a
second time. An abstract ledger that stores only the set of completed
requests records the same set after both applications.

Run both ledger comparisons from the repository root:

```sh
inbox=examples/durable-inbox/durable_inbox.model
ledger=examples/inbox-refinement
out=$(mktemp -d)
mkdir "$out/effects" "$out/counts"
model-workbench refine "$inbox" "$ledger/effect_ledger.model" \
  "$ledger/effect_mapping.json" --scenario Forgotten --property AtMostOnce \
  --abstract-scenario Ledger --abstract-property EffectWasSubmitted \
  --evidence-dir "$out/effects"
model-workbench refine "$inbox" "$ledger/counting_ledger.model" \
  "$ledger/counting_mapping.json" --scenario Forgotten --property AtMostOnce \
  --abstract-scenario Ledger --abstract-property CountedOnce \
  --evidence-dir "$out/counts"
```

Both commands return exit 1 for different reasons. The effect ledger
allows every step, including the repeated application as an idempotent
record operation. Its projection hides the `AtMostOnce` failure in
56 reachable states. The counting ledger retains the distinction and
rejects 48 concrete transitions that would increment an effect again.
Replay each failure against the ledger that reported it.

```sh
model-workbench replay-refinement "$inbox" "$ledger/effect_ledger.model" \
  "$out/effects/safety.refinement.json"
model-workbench replay-refinement "$inbox" "$ledger/counting_ledger.model" \
  "$out/counts/transition.refinement.json"
```

With `--scenario Safe`, both mappings pass. The example tests also check
each abstract guarantee on its own reachable states.

## Try one fairness relaxation at a time

With a labeled temporal scenario, run the baseline and try each assumption
change independently.

```sh
model-workbench fairness model.model --scenario Baseline \
  --property Progress --relax --trace-dir evidence
```

The checker tries weakening and dropping each labeled strong assumption.
It tries dropping each labeled weak assumption. The report counts unlabeled
assumptions that it left untested. With no labels, it runs only the baseline.
A shared work limit covers checking and replay. The report shows which
checks were left unstarted. The result for one change doesn't establish the
result for combinations.

Replay a saved counterexample against its paired model, such as
`model-workbench replay evidence/01.model evidence/01.trace.json`.
The derived source keeps the original query and expectation.
The relaxation report uses the verdict of the derived check.

## Record the result each query should reach

Write the expected verdict after each query so the model doubles as a regression suite:

```text
check NoSkippedPage in LateBookmark expect violation
check NoSkippedPage in RoutineInspection expect holds
find reachable Recovered in RoutineInspection expect found
```

Run every query and save the witnesses:

```sh
target/release/model-workbench check examples/print-shop/print_shop.model --all --trace-dir witnesses
```

The command exits 0 when every query meets its expectation. It exits 1 for a mismatch, 2 for an error and 3 for a cutoff. Replay a saved witness with `replay MODEL witnesses/SCENARIO-PROPERTY.trace.json`. An expected violation passes the check. The [reference](reference.md#expected-outcomes) lists the verdict words.

For a batch of quality checks, add `--all --quality --jobs N` to
run independent observations on up to eight native workers.
Workbench emits the verdict, observations, and any trace for each
query in declaration order. Each query keeps its own work allowance.
The default remains one worker.

Use `--all --verdict-words` to put the verdict first on each text line.
Checks with an expectation also show its judgement. The summary labels the
counts that determine the exit status. A failed trace write keeps the
verdict on the line and adds a publication error.

For a long sensitivity run, add `--progress`. Standard error shows
processed cells, definitive checks, verified witness replays and work
charged as Workbench accounts for cells in order. A processed cell may
have reached its allowance or run out of shared work before starting.
Progress leaves standard output and the verification budget unchanged.

## Check a property in another scenario

Use `--ad-hoc` to check a declared invariant or temporal property in
a scenario that has no query for it. Existing queries keep their
expectations. An ad hoc check has no expectation of its own.

To save a trace, configuration, or diagram, use `--derived-model PATH`
with a new destination. This writes a copy of the source with the added
query. Replay a saved trace against that derived file.

Use `--declared-or-ad-hoc` in scripts that should reuse an exact
declared query and its expectation when present. If the scenario lacks
that query, Workbench adds a check for a state, transition, or temporal
property without an expectation. Invalid or ambiguous declarations
produce a diagnostic.

```sh
model-workbench check design.model --scenario Candidate --property Safe \
  --declared-or-ad-hoc --json
```

When the script saves a trace, configuration or proof from a synthesized
query, pass `--derived-model PATH` and keep that copy with the evidence.
If the query is already declared, Workbench uses the original model and
leaves the requested derived path untouched. The v2 report's
`request.query_origin` records the selection. A synthesized result binds
the original digest there and the derived model digest in
`source_sha256`.

## Save a machine-readable check result

Use `--json` for the latest report schema in a single check or batch.
The command writes one versioned record to standard output after it
accepts the arguments. Read the `schema` field before interpreting the report.
Single checks support `--trace PATH`, `--instance-out PATH`, and
`--instance PATH`. Use `--trace-dir DIRECTORY` with `--all`. See the [migration guide](check-report-migration.md)
for evidence receipts and exit codes.

```sh
model-workbench check examples/fair-lock/fair_lock.model \
  --scenario Weak --property MutualExclusion --json > result.json
```

The record includes the exact source digest when the source can be
read within the size limit. It also records the selected options
and the resolved scope and bindings. The CLI records the Git revision
when building from a checkout, with a dirty suffix for tracked changes.
Set `MODEL_WORKBENCH_REVISION` when building from a source archive or to
supply an explicit identity. The CLI reports an unknown revision when
metadata is unavailable.

Work limits and search counters are decimal strings so readers can
recover their exact values.
A diagnostic can prevent a verdict, and an output error can occur
after a verdict. A trace marked `saved` can be checked with `replay`.

With `--all --json-v1`, the `model-workbench/check-all/v1` report lists
declared queries in source order. Each query gets the full work limit.
The totals separate completed checks, work cutoffs, diagnostics and
unstarted queries. A failed trace write leaves the verdict in its row.
A saved trace has a name relative to the trace directory and a SHA-256
digest. Use `replay` to validate the witness.

Use `--json` with fairness `--scenario` or `--setting`. The
`model-workbench/fairness/v1` report preserves caller order and gives each setting an ordinal. It
records observed trigger counts and keeps the check outcome, replay
verification and trace publication separate. Verified replay work
counts successful replays. An interrupted replay leaves its own work
unreported.

(compare-two-saved-check-results)=
## Compare two saved check results

Run `model-workbench compare-runs before.json after.json` to compare
ordinary v1 and v2 reports from single checks or `check --all`. For an
owned solver report, use v2. The command aligns a check by its scenario
and property. It displays verdict changes separately
from changes to the inputs, checker, and options. A cutoff remains
visible even when both reports stopped at the limit. If a report could
not discover its queries, the comparison shows that the inventory
is unknown. An unsupported check is identified separately.

The command compares recorded outcomes. Use proof verification or replay to validate
the evidence behind an outcome.

Each report can be up to 32 MiB. A valid comparison exits successfully
even if the results differ. Invalid reports exit with code 2.

## Reuse a graph across fairness settings

In the browser, open **Fair Lock** and select `NoStarvation` in `Weak`.
Under **Coverage**, choose **Check progress across scenarios**.
Weak fairness allows starvation when the lock becomes available only
intermittently. Strong fairness rules out that schedule. The comparison
keeps your selected witness step so you can examine the failure again.

The browser lists compatible scenarios in source order and can reuse
their graph. The first scenario that passes need not have the weakest
assumptions. Checks and replay share one work limit. If a replay never
started, the comparison has no verified replay for that row.

To ask whether Strong is minimal among these two choices, select
**Order settings to find minima**. Name the axis `Acquisition`. Enter
`0` for Weak and `1` for Strong. Run **Check progress across scenarios**
again. Weak fails, so Strong has no lower passing setting in your list.
This says nothing about unlisted scheduling rules.

Use **Add axis** when two safeguards can change independently. A setting
ranked 0 for dispatch and 1 for delivery is incomparable with one ranked
1 for dispatch and 0 for delivery. The editor leaves the order up to you.
**Clear ordering** returns to the ordinary comparison.

The CLI searches each scenario afresh by default.
For scenarios that share a model binding, pass `--reuse-graph`
with either `--scenario` or `--setting`.

```sh
model-workbench fairness examples/fair-lock/fair_lock.model \
  --property NoStarvation --setting Weak=0 --setting Strong=1 \
  --reuse-graph
```

The comparison can retain a completed graph for the current
binding. Each setting still pays the ordinary work charge and
checks its own fairness assumptions. Results, work cutoffs, and
replayable evidence follow the same rules in both modes.

The `--relax` command has its own report and evidence workflow.

## Compare the inputs of named scenarios

Use `compare` when named scenarios have different effective bindings
or scopes. Each scenario gets a separate check of the same property
and its own work allowance. The first scenario identifies the
baseline for the input differences.

```sh
model-workbench compare examples/copied-logbook/copied_logbook.model \
  --property NoPageSkipped --scenario TwoOfThree \
  --scenario TwoOfThreeLostPage --scenario TwoOfThreeOvertaken \
  --scenario AllFaults
```

`AllFaults` changes the question policy as well as introducing both
faults. The binding differences show why it represents a different
experiment. Differences describe selected inputs. Two scenarios can
share those inputs and still declare different fairness assumptions.
Use `--trace-dir` to save ordinary traces for replay.

## Check that a late update cannot move a cursor backward

A device stores its progress as a numbered position. An older update can
arrive after a more recent one. If the device applies the older update,
it can move its position backward.

Run the example from the repository root.

```sh
model-workbench check crates/workbench/tests/fixtures/step_property.model \
  --all --trace-dir step-evidence
model-workbench replay crates/workbench/tests/fixtures/step_property.model \
  step-evidence/Broken-NeverBack.trace.json
```

In the failing trace, `advances` moves the position to `N1`, then `late`
moves it back to `N0`. The action invariant compares those two values.
The example also checks the same guarantee using a saved highest position.
Both properties hold when the policy rejects the late update.

## Check progress

Add `--progress` to a single check to see what the work limit interrupted.
For an invariant, the output shows the deepest fully checked layer when one
is available. For a temporal query, it shows the search phase and whether
the active instance's reachable graph was complete. For example, a cutoff
during suffix reachability can report a complete graph while the temporal
check is still unfinished. A cutoff before graph construction can have
unavailable progress.

The temporal fragment is `always(P implies eventually(Q))`, optionally
universally quantified. The checker grounds weak and strong fairness for
each admissible configuration. Pin an instance to investigate one
configuration or leave constants unbound to check them under a shared
work limit. A failing trace records the configuration that produced it.

## Use representative coverage honestly

Structural queries may request `--canonical-keys name,version` where symmetry is certified. Counts describe representatives actually visited. Generated behavioral checks retain labeled coverage. A saved representative can be checked as one concrete configuration.

## Initialize several maps in one quantifier

Define each map at every key to give the checker a single candidate start
state. For example, this initializer sets both copies of a position to the
same value for every device.

```text
init {
  all d in Device: (local[d] == Origin and durable[d] == Origin)
}
```

The checker certifies the candidate and evaluates the original initializer
against it. The check output shows whether it used direct initialization.
If a single check falls back to enumeration, its text output gives the reason.
Partial expressions can prevent a totality proof. Repeated definitions and
values that depend on the current state can prevent certification of a
unique start state.

## Increase a budget deliberately

`--work-limit N` changes the semantic work cap, not the finite model. A cutoff is incomplete exploration. In the [quorum example](quorums.md), the generic exhaustive search needs more than five million units to find a robust design. Automatic selection can find one within that budget.

## Work in the browser

Run explicitly. Changing any run input marks old results stale and cancels active work. A retained pin stays visibly incompatible after a source edit until you replace or unpin it. Cancel and watchdog failure are transport statuses; they are not checker cutoffs. Import/export uses local files and exact artifact bytes.

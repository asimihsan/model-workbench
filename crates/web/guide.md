# Model Workbench in the browser

[Launch the browser workbench](./) with JavaScript and WebAssembly enabled.
The checker runs locally. Use the [Rollback walkthrough](../docs/models/rollback/index.md)
to reproduce a failure without installing tools.

Choose a model, scenario and property, then select **Run check**.
Automatic selection chooses an engine for the query. Inspect the
selection reason. Replay an execution witness against the same source.
For a structural failure, inspect the counterexample configuration. To
compare a structural result with ordinary enumeration, choose **Require
exhaustive** in **Advanced search options** and run again.

For a structural question, try **Project unread constants** under
**Structural generation**. Clear pins and canonical keys and leave the
engine on automatic selection. If neither the facts nor the question
reads a constant, the checker can use one value to represent its domain.
With **Coverage: projected**, the count describes admissible representatives.
To count labeled configurations visited, rerun with **Generic**. A search
can stop at the first witness, so either count can be partial.

Try [Package installation](./?example=packages). Can two versions of the
same dependency appear in a catalog? Select `inferred` and `VersionClash`.
In **Advanced search options**, enter `name` under **Canonical keys** and
run the check. Workbench cannot certify this key because two versions
can share a name. Choose **Use name and version** and run again. The model requires
each pair to be unique. Workbench can now ignore permutations of anonymous
package identities. The example it finds shows a possible clash in the
catalog.

Choose **Clear canonical keys** and run `CanInstall` in
`guarded`. The witness shows that the guard still lets a package with
dependencies install in a catalog containing a clash. It does not show
two conflicting versions installed together. To check for a broken
dependency, run `InstalledDependencies` in `inferred` and then in
`guarded`. Only the first policy allows a replacement to break the
dependencies of an installed package in this scope. Read the `requires`
relation to see which package depends on which. In a generated catalog,
`Lib` can depend on `App`.

Open **Run a group of checks** in Rollback. Choose **This property across
scenarios** with `ConvergedWhenQuiescent` selected. The FIFO guarantee holds,
but reordered delivery violates it. The first listed check for this property supplies
the baseline. Look for **order changed from Fifo to Reorderable** under the
second verdict. Choose **Rerun to inspect** on the
violation to see and replay the execution. This replaces the list.
**All declared checks** also checks whether each queue can drain.

The comparison covers scope and fixed bindings. A free constant can
take different values in different checks. A cutoff can still show
changed inputs. A diagnostic or a selection larger than 64 KiB makes
that comparison unavailable. The list shows up to eight changes per
scenario and counts any others. Long values may be omitted.

When **Share exploration across compatible safety checks** is available,
Workbench can visit the same graph once for up to eight consecutive safety
checks in one scenario. Each check keeps its own verdict and work limit.
The status counts groups handled by the shared checker. A group can
reach its work limit during setup before visiting any transitions. Zero
means the checks ran independently. If the combined evidence exceeds the 8 MiB
limit, clear the checkbox and run the group again. A work cutoff still
leaves the corresponding question unresolved.

Groups use the open source and run up to 32 checks in declaration order,
each with its own work limit of up to 5,000,000. Clear any pinned configuration
and canonical keys and leave generation and execution on Automatic.
Under **Verification engine**, choose **Automatic selection** if you were
using **Legacy exhaustive report**. Cancelling discards the entire group. A cutoff leaves that row unresolved.

When a query declares an expectation, read the verdict first. For example,
add `expect violation` to the end of `check ConvergedWhenQuiescent in
reorderable` in Rollback and run the check. **Expected violation · met**
means the check found the defect you predicted. The device still runs the
wrong release. Add the same expectation to the FIFO check to see **unmet**
beside a holding guarantee. A cutoff leaves the expectation **unresolved**.
These labels apply to the declared query. A pinned configuration, a replay
and a legacy report do not receive a new expectation assessment.

For a passing state invariant, **Check coverage** runs a separate
labeled search to show which conditions were exercised. A cutoff leaves the question unresolved.

### Work from a declaration

In Rollback, place the cursor on `check ConvergedWhenQuiescent in reorderable`.
Choose **Run ConvergedWhenQuiescent in reorderable** below the editor.
The declaration names the scenario. Moving the cursor alone never runs a check.
Use **Tab** then **Enter** or press **Alt+Enter** for the source action.
**Ctrl+Enter** or **Command+Enter** runs the toolbar selection.

Place the cursor on `var running` and choose **Add running to Compare**.
Select `fifo` as the alternative and run the comparison. The values agree
through state 2. The third call is blocked, so this comparison cannot tell
you whether later values would agree. Choose **Show declaration** beside
the variable, then **Back to comparison** to return to the same evidence.

Choose **Before blocked call** to inspect the queue in state 2.
**Show guard for deliver** selects the rule that decides which command
can run. Under FIFO, the rollback cannot skip the upgrade ahead of it.
Press **Alt+Enter** to return to the blocked call. The comparison stays
at state 2. Editing the model clears these links until you compare again.

Choose **Next** twice to inspect state 4 of the original execution.
**Inspect baseline guard for deliver** selects the same rule. This time
**Alt+Enter** returns to the upgrade at state 4. The original execution
delivered both commands. FIFO blocked the rollback at call 3, so there
is no corresponding FIFO state 4.

On the invariant declaration, check coverage in the named toolbar scenario.
This runs a separate investigation. Clear a configuration pin before using
source actions. After editing, wait for the model to be ready again.

### Try a different delivery order

In Rollback, run `ConvergedWhenQuiescent` in `reorderable` and replay the
violation. Choose **order = Reorderable** under **Preview a setting in
source**, or place the cursor on `bind order = Reorderable`. The preview
names the scenario that owns the setting and any scenarios that inherit
it. **Alt+Enter** focuses the choices. Choose **Replace Reorderable with
Fifo** and run the same check again.

The guarantee now holds in this finite scope because the channel excludes
the failing delivery order. A real deployment that can reorder commands
still needs a repair. The scenario name and expectations stay unchanged.

With focus in the editor, undo once and run the check again. The original
failure returns. Editing and undo both leave previous evidence stale.
Opening another file starts a fresh undo history.

The preview supports local Boolean literals and plain enums with 2 to 16
choices. Edit inherited settings at their declaring scenario. Use LF or
uniform CRLF line endings. The preview skips computed expressions,
payload enums and models with more than 64 scenarios, 128 constants or
128 explicit bindings. The editor remains available for manual changes.

### Response coverage

For a temporal property with one response clause, choose **Check coverage**
to see which actions occurred while a response was due. A fault that
occurs only after completion tells you little about recovery.

To verify a witness without losing your place, choose **Replay this
execution** beside it. The checker validates the steps against the model.
The original verdict stays visible. Use **Configuration and traces** to
replay a saved file instead.

### Can I remove a repeated loop from a trace?

Try **Fair Lock** with `NoStarvation` in `Weak`. Run the check and choose
**Shorten repeated loop** beside the witness. The first step stays.
The next three steps repeat twice, so seven steps become four. Workbench
checks the original, looks for an exact repetition of the loop, then
checks any shorter trace against the same model. Choose **Save shorter
trace** to keep a separate file. The original stays on screen. If the
loop has no exact repetition, a different path might still be shorter.

### Why can a waiting client starve?

Choose **Fair Lock** and select `NoStarvation` in `Weak`.
Under **Coverage**, choose **Inspect fairness assumptions**.
Each client has two weak obligations, to acquire and to release.
Does a waiting client get a turn if the lock keeps becoming available
and someone else keeps taking it? Inspection alone cannot tell you.

Run the check. Beside the repeating
execution, choose **Replay and explain fairness**. Find the `acquire`
rule with zero satisfying pairs and some enabled positions. Follow
**Enabled at state** and **Disabled at state**. Who holds the lock
when the waiting client loses its chance?

The explanation spends up to 100,000 additional work units on diagnosis.
After Bob acquires the lock, Alice’s acquisition has no state-changing
successor. The model uses a relation for acquisition, so the result
does not identify a specific false guard. Release uses a guarded update.
Look for its false condition after a release.

Choose **Disabled by step 3** on the waiting client’s rule. The selected
step shows Bob acquiring the lock. Return to state 2 to see the free lock.
Step 6 repeats the change. Weak fairness allows this pattern to continue
because Alice cannot acquire the lock while Bob holds it.

Weak fairness requires a turn only if the action stays enabled.
Strong fairness also covers repeated opportunities. A validated replay
confirms the violation in `Weak`. It explains one execution.

Choose **Compare fairness assumptions**, select `Strong`, then choose
**Compare scenarios**. Choose **View comparison** beside the controls.
The comparison runs a fresh baseline check.
Look for two answers. Which rule excludes the loop? Does the separate
check of `Strong` rule out starvation throughout this finite scope?
Use **Back to original witness** to return to the step you selected.

### Draw an execution

To draw a failure, choose **Rollback**, `reorderable` and
`ConvergedWhenQuiescent`. Run the check, choose **View result**, then
**Draw execution diagram**. Choose **Actual size** to read a small
label, then **Fit width** to see both participants. Follow the four
messages in order. Which release arrived last? Compare the state after
each delivery in the witness.

Choose **Show initial state and bindings**. Find `order=Reorderable`
and the empty queue. Which command leaves the queue first? Choose
**Show changes only** to return to the shorter drawing.

Choose **Copy as Markdown** to paste this view into a design review.
It includes the diagram and the model and trace digests. Review the
values before sharing. If the browser blocks copying, choose **Save
Markdown**.

**Save Mermaid** exports the drawing as text. Choose **Save trace**
to replay the execution independently. The local renderer draws up to 128 steps within
a 48 KiB diagram and a 64 KiB report. The witness remains available
if the drawing exceeds a limit.

A saved configuration restricts the next query to that design. Clear the
pin before searching for alternatives. A replay explains one execution.
Check the proposed repair independently within its stated scope.

- [Worked examples](../docs/examples/index.md)
- [Task guides](../docs/how-to/index.md)
- [Language and interfaces](../docs/reference/index.md)

## Browser agents

On browsers exposing `document.modelContext`, the top-level application
offers these experimental WebMCP tools. They use only explicitly supplied
input. They cannot read your editor, pins, files or previous results.
Your agent receives the result. Share only models you may send to that
agent.

- `model_workbench_resolve_bundle` takes an entry ID as `entry` and a
  complete JSON manifest as the string `bundle` (up to 2 MiB). Try the
  [release bundle](../examples/rollback/releases.bundle.json) with
  `deployment` and then `rollback`. Pass each resolved `report.source`
  unchanged to the other tools. In scenario `Small`, check `StaysAtV1`
  for deployment and `StaysAtV2` for rollback. Replay each failure.
  Adding `V3` to the shared enum changes both source digests, so an old
  trace no longer replays against either updated model. Keep the original
  bundle and entry alongside each trace. Resolution alone checks no property.
- `model_workbench_describe` takes `source` and lists declared scenario
  and property pairs. It returns state variable names in declaration order
  as `variables`. Set `include_action_locations` to `true` for a
  `locations` object using `model-workbench/editor-locations/v2`. Read
  each span from the original UTF-8 bytes, starting at `start` and
  stopping before `end`. For example, find the `deliver` action in
  Rollback and follow its second assignment to `running`. A declared
  assignment can leave its value unchanged. Check the witness to see
  what happened. The tool returns `output_limit` if the reply exceeds
  64 KiB. Omit the option to request the compact inventory again.
  Description does not validate every expression.
  Set `include_reduction_choices` to `true` for a `reduction_choices`
  object. Each key names an enum with at least two variants that carry
  no payload. The list contains those variants in declaration order.
  Ask `model_workbench_inspect_reduction` whether the selected property
  and model allow a proposed group to exchange identities.
  Set `include_fairness_groups` to `true` for a `fairness_groups` array
  aligned with `queries`. For Fair Lock, the two `NoStarvation` rows share
  a group. Try a fairness contrast between them. Equal numbers suggest
  matching scopes and fixed binding expressions for the same property
  in this reply. A null entry offers no suggestion. The comparison
  still checks compatibility. Use Behavior to compare different policies.
- `model_workbench_check` takes `source`, `scenario`, `property` and a
  decimal string `work_limit` from `"0"` to `"5000000"`. It checks the
  selected pair by ordinary exhaustive checking in a separate worker.
  To see why Rollback fails, choose `reorderable` and
  `ConvergedWhenQuiescent` with `"include_trace": true`. Pass the returned
  `trace` string unchanged with the original source and a new work limit
  to `model_workbench_replay` or `model_workbench_replay_diagram`.
  The check itself does not run replay. A successful request for a trace
  returns `null` in that field when there is no execution witness.
  Inspect the outcome separately. A cutoff is inconclusive.
  To check another property on the same configuration, set
  `"include_instance": true`. Pass the returned `instance_artifact` string
  unchanged as `instance` to `model_workbench_check_verified`. Keep the
  source and scenario and select the other property with solver `auto`.
  The new verdict applies only to the pinned configuration.

  You can request both artifacts together. A structural search can find
  an instance without an execution trace. When the check selects no
  configuration, the requested `instance_artifact` is `null`. Omit both
  flags for a summary or retry without them after `output_limit`.

  Two optional settings default to `auto`. Use `generation` to require
  `generic` or `structured` configuration generation. For a structural
  query, `projected` can use one representative for each unread constant.
  Read `generation` for the request and `engine` and `coverage` for the
  reported search. If every constant matters, coverage stays `labeled` even
  with `projected`. An unsupported request produces a diagnostic. A cutoff
  can occur before the engine selects a generator.

  To cross-check Rollback, repeat the FIFO check with
  `"execution": "enumerate"`. This enumerates initial states.
  Rollback still applies its guarded `when` updates. For models with
  relational `where` actions, this setting also enumerates candidate
  destinations. Compare the verdict and `stats.work` with the default.
  The `execution` object describes which shortcuts were available.

  For the package example above, pass `"canonical_keys": ["name","version"]`.
  Supply one to 32 distinct map names in order. Omit this option for
  projected generation. Read `coverage` before interpreting the count.
  With `representatives`, the count excludes equivalent row permutations.
  The engine returns the ordered keys. Changing the order can change
  which witness appears first or whether the search fits the budget. A cutoff before certification can
  still report `labeled` with zero candidates.
- `model_workbench_check_verified` takes the same four inputs as
  `model_workbench_check` plus `solver` (`auto`, `exhaustive` or `owned`).
  Start with `auto`. Read `report.result.verdict`, `report.result.solver`
  and `report.result.evidence` together. A contradiction in the facts
  means there is no legal configuration. A cutoff leaves the question open.
  Pass `report.trace` unchanged to replay when present. To check only one
  configuration, supply `report.instance_artifact` as the optional
  `instance` string (up to 1 MiB) with the same source and `auto`.
  Omit `instance` to check the full scenario.
- `model_workbench_check_all` runs declared checks in source order.
  Supply `source`, `solver` and a decimal `work_limit` **per check**.
  With `auto` or `exhaustive`, adjacent compatible safety checks in the
  same scenario can share exploration in groups of up to eight. Each keeps
  its own work allowance, verdict, trace and saved configuration.
  `share_safety_requested` records the preference. `shared_groups` counts
  groups the engine shared. Set `"share_safety": false` to run independently.
  For example, try `auto` and `"1000000"` on the four Rollback checks.
  To compare only the convergence guarantee, add
  `"properties": ["ConvergedWhenQuiescent"]`. To check only the failing
  design, also add `"scenarios": ["reorderable"]`. Omit both lists for
  every check. Each supplied list accepts 1 to 32 distinct names.
  Every name must match a declaration after applying both filters.
  With filters, `selection.indices` gives the original zero-based positions.
  `selection.missing_combinations` counts undeclared pairs when both lists
  are supplied. Those pairs receive no verdict. Limits apply after selection.
  Inspect each entry in `rows` as you would a single verified check.
  `checked` includes violations. A per-check diagnostic or cutoff makes the batch
  `incomplete`. Other rows still carry their own results.
  A parse or declaration error returns `diagnostic` without rows.
  An empty selection returns `no_queries`. More than 32 checks or over
  5,000,000 requested work units in total returns `batch_limit` before
  search. If the complete response exceeds 64 KiB, the tool returns
  `output_limit`. Use individual checks to retrieve larger batches.
- `model_workbench_compare_scenarios` compares one `property` in 2 to 32
  distinct `scenarios` in the order you supply. Pass `source`, `solver`
  and a decimal `work_limit` per check. The batch limits above apply.
  The browser accepts verified queries including reachability. The native
  `compare` command accepts invariants and temporal checks in up to 64
  scenarios. Changes cover only scope and fixed bindings.
  For Rollback, use `["reorderable","fifo"]` and `ConvergedWhenQuiescent`.
  The first row is the baseline. The second lists `order` in
  `changes.bindings`. Inspect both `report.result.selection` objects
  to see the values and scopes. A binding present in only one selection
  is free in the other, even if a witness assigns it a value.
  A diagnostic makes the affected comparison unavailable (`changes: null`).
  A cutoff can still show input differences. Check each verdict independently.
  Use contrast to ask what happened to a particular execution.
- `model_workbench_contrast` takes `source`, `mode` (`behavior` or `fairness`),
  `baseline`, `alternative`, `property` and the same decimal `work_limit`.
  The allowance covers the whole comparison. Inspect `report.assessment`
  for what happened to the original failure. Read
  `report.alternative.result.outcome` separately. A repair can exclude
  one failing path and still allow a different failure.
  To investigate a saved failure, supply its exact text as
  `baseline_trace`. The baseline then reports `origin` as `supplied`
  and has no new search result. Check that `baseline.replay.status`
  is `verified` before using its evidence. For a fairness comparison,
  you can also supply a common configuration as `instance`. Behavior
  comparisons use the constants fixed by each scenario.
  In behavior mode, pass up to 16 distinct names from `variables` in
  `observables`, such as `["pending","running"]` for Rollback. Each
  compared state costs one extra work unit per name. Read
  `report.assessment.observations.variables` in request order. Check
  `compared_states` against `scheduled_states` before drawing conclusions.
  A blocked call has no destination. A missing comparison leaves the
  variable relationship unknown.
- `model_workbench_replay` takes `source`, `trace` (up to 1 MiB of UTF-8)
  and `work_limit`. Pass the original trace string unchanged. A
  `valid_replay` verifies that execution against the source. The tool also
  checks that the returned bindings, states, calls and loop match the
  supplied trace. If the full report exceeds 64 KiB, use **Verify by
  replay** beside the witness. The viewer keeps the states in a local
  worker and displays a compact receipt.
  Set `explain_fairness` to `true` to include `report.fairness`.
  Finite executions return null. For a loop, `replay_fairness_v1`
  reports the first 32 grounded rules and the first 128 positions
  per rule. Counts cover the entire loop. A `satisfied` pair also
  counts as enabled and can carry a different action label.
  Position zero starts at `loop_start`.
  For a loop, `report.disabling_edges` has kind `replay_disabling_v1`.
  Its `rules` rows follow the same order as the fairness rules. Each
  `count` includes every transition from enabled to disabled, including
  the closing transition. The first 128 `sources` are absolute state
  indices. Source 2 means step 3. The viewer links the first four per
  rule. An action can disable itself by succeeding. These observations
  alone do not explain which guard failed.
  Add `guard_work_limit` as a separate decimal string from `"0"` to
  `"5000000"` to diagnose those steps. Read `report.guards` on loops.
  Each edge names its zero-based rule and source. A false guard can
  include a half-open UTF-8 byte span. Check `exhausted` before using
  the result. A diagnostic cutoff leaves a valid replay intact.
- `model_workbench_shorten_loop` takes `source`, `trace` and `work_limit`.
  Use it for temporal traces with repeated copies of the same loop.
  Only `shortened` returns a replacement in `report.outcome.trace`.
  Each step must match, including its arguments and destination.
  `unchanged` means this loop contains no exact repetition.
  `cutoff` names the interrupted phase in `report.outcome.phase`.
  Both replays and the repetition scan share the work allowance.
  The agent response limit is 64 KiB.
- `model_workbench_replay_diagram` takes `source`, `trace` and `work_limit`.
  Set `detail` to `full` for the starting state and scenario bindings.
  Omit it or use `explained` for the shorter diagram.
  Read `report.mermaid` as sequence diagram text after `replayed_diagram`.
  A diagram can include up to 128 steps and 48 KiB of text. Keep the
  original trace to reproduce the execution.
- `model_workbench_continuation_choices` takes the same four inputs as
  `model_workbench_check`, plus the original `trace` and `instance`
  strings from a temporal violation (use `report.instance_artifact` for
  `instance`). Set `through` to the number of original steps to keep and
  `limit` to an integer from 1 to 64. Only `complete` lists every next
  step. A `truncated` list or `cutoff` can omit alternatives.
- `model_workbench_continuation_check` replaces `limit` with `selected`.
  Pass `JSON.stringify(report.choices[i])` including the destination.
  In [Order Delivery](../examples/delivery-policy/order_delivery.model),
  check `DeliveredAfterAcceptance` in `ScheduledRetry` with
  `model_workbench_check_verified` and `solver` set to `auto`. Keep
  one step, then list four choices. Several have the same action name.
  Delivery discharges the obligation. Queuing a retry admits no fair
  failure for this obligation. Forgetting the order still allows a fair
  failure. Replay `report.failure_trace` to see why. A successful branch
  does not establish progress for the whole design.
- `model_workbench_check_recording` takes `source`, `scenario`, `work_limit`,
  `mapping_kind` (`observation` or `operation`), and the original UTF-8 JSON
  text of the `mapping` (64 KiB) and `recording` (256 KiB). Preserve whitespace.
  The recording selects the property and configuration. A match explains
  only the observed run. A mismatch identifies the first incompatible
  observation. An unresolved result leaves the comparison open.
  Pass `JSON.stringify(report)` from a match to the response tool.
  Use the native CLI for results above the 64 KiB tool response limit.
- `model_workbench_recording_response` takes `source`, a response
  `property`, `work_limit`, the exact matched check JSON as
  `recording_report` (up to 16 MiB), and `grounding` as compact
  `JSON.stringify` text of the typed bindings. Use the string `[]` for
  an unquantified response. In a retry investigation, compare the path
  after submission with the path after delivery. A null `responded_at`
  means the request was still pending at the last observed state. A
  cutoff leaves the remainder unknown. This replays one modeled path.
  Use `check-recording` to check raw observations and their mapping.
- `model_workbench_recording_continuation` takes those same inputs and
  a `trigger` from `report.obligations[i].triggered_at`. For
  `fair_failure`, pass `report.outcome.trace` to `model_workbench_replay`.
  The failure shows a possible future in the model. The recording alone
  cannot tell you whether the application will take that path.
- `model_workbench_relax_fairness` takes `source`, `scenario`, `property`,
  `work_limit` and an optional `instance` artifact. It tests weakening
  each labeled strong rule and dropping each labeled rule independently.
  Read `report.relaxation.rows` in order, starting with the baseline.
  A violation after one edit only applies to that change. The checker
  leaves unlabeled rules in place. Inspection has a separate allowance
  of 5,000,000 units. Each violation uses the remaining work to replay
  before the next check. Look for `incomplete` even if all checks finished.
  For a verified violation, request `evidence_row` (integer 0 to 63) to
  get one model and trace. Row 0 is the baseline. When
  `report.selected_evidence.artifact.status` is `pair`, pass its `source`
  and `trace` unchanged to `model_workbench_replay`. An earlier pair can
  remain available if a later replay runs out of work. If the reply exceeds
  the 64 KiB tool limit, retry without `evidence_row` for the digests and
  use the CLI to save files. Each request reruns the full comparison.
- `model_workbench_compare_fairness` takes `source`, `property`, 1 to 64
  ordered `scenarios`, a shared `work_limit` and an optional `instance`.
  Set `reuse_graph` to false to rebuild each graph. Read
  `report.comparison.rows` by ordinal. A `compared` reply can include
  violations. An `incomplete` reply can contain a complete comparison
  with insufficient work to replay a violation. Check both statuses in
  `report.comparison.summary`. The first listed hold need not be minimal.
  For Fair Lock, compare `NoStarvation` with `scenarios: ["Strong","Weak"]`
  and `coordinates: [[1],[0]]`. Inspect `rows[0].setting.minimality`.
  Strong is minimal among these settings only after Weak fails. If the
  budget ends after checking Strong, Weak remains an unresolved predecessor.
  The coordinates express your ordering. They cannot establish whether
  one assumption implies another.
- `model_workbench_inspect_fairness` takes `source`, `scenario`, `property`
  and `work_limit`. Supply the exact `instance` artifact if constants are free.
  For Fair Lock, inspect `NoStarvation` in `Strong`. Look in
  `report.assumptions` for two groups and four obligations. Each client
  has a weak release rule and a strong acquisition rule. In `Weak`,
  the acquisition rules are weak too. Which assumption changes whether
  a waiting client can starve? Use a fairness contrast to check.
  An `inspected` reply has kind `fairness_assumptions_v1`.
  `report.pin_sha256` identifies the exact instance bytes or is null
  when the model fixes the configuration and you omit the pin. Each group
  names the declaring scenario and a half-open UTF-8 byte span in the
  input. Its zero-based `obligation_indices` can repeat or be empty.
  A cutoff returns a diagnostic without a report. Inspection checks the
  configuration and grounds the rules. It explores no transitions.
- `model_workbench_inspect_reduction` takes `source`, `scenario`, `property`
  and `work_limit`. It plans the same search as `inspect-property --explain-search`.
  Ask about `MutualExclusion` in Fair Lock's `Weak` scenario. The planner
  declines because `acquire` uses a relational transition. Ordinary checking
  remains available. A `ready` decision lists required and omitted state
  variables. It establishes eligibility only. No states have been explored.
  Set `analysis_work_limit` to cap dependency analysis within the overall
  allowance. A cutoff leaves eligibility open. To propose interchangeable
  identities, supply `classes` such as `[{"sort":"Peer","members":["A","B"]}]`.
  Use one group per sort and at most 16 adjacent swaps in total.
- `model_workbench_check_reduced_safety` accepts the same inputs as
  `model_workbench_inspect_reduction`. Run Rollback's
  `ConvergedWhenQuiescent` in `fifo` and then in `reorderable`.
  The first returns `holds`. The second returns `violation`. Pass the
  exact text in `report.trace` to `model_workbench_replay` with the original
  source and a fresh work allowance. A saved trace here travels inline.
  If export failed, inspect `report.report.trace.diagnostic` instead.
  Read `report.report.check.result` for representative counts and work.
  Representatives can stand for multiple concrete states. A `cutoff`
  leaves the question open, even during counterexample replay.
- `model_workbench_inspect_property` takes `source`, `scenario`, `property`
  and `work_limit`. For Rollback, inspect `ConvergedWhenQuiescent` in
  `fifo`. The condition reads the pending queue through a helper.
  The `publish` action can update the intended release. Look in
  `report.observations.sections` for reads and `report.influence` for
  upstream dependencies. These are possible dependencies. Run a check
  to establish reachability. Temporal properties can have known reads
  but unknown upstream influence. A cutoff leaves the analysis incomplete.
- `model_workbench_pending_coverage` takes `source`, `scenario`, `property`
  and `work_limit` for one temporal response clause. Each row counts
  named edges, pending obligations on those edges and how many the
  action resolved. One edge can serve several obligations. Only an
  exhaustive search can establish that an action never occurred while
  a response was due.
- `model_workbench_invariant_coverage` takes `source`, `scenario`,
  `property` and `work_limit`. For a state invariant, read
  `report.verdict` separately from `report.branches` and `report.actions`.
  For an implication, `entered[0]` records whether the condition was
  false and `entered[1]` whether it was true. If the engine simplifies
  a branch before execution, branch coverage can be `unsupported`
  even when the invariant holds and action coverage is complete.
  In Rollback, try `fifo` with delivery disabled. The invariant holds
  even though the implication never sees its true condition. Only
  exhaustive coverage establishes absence. A cutoff leaves gaps unknown.

For either coverage tool, read `status` first. A `cutoff` can include
observations from a partial run. An `execution_error` supplies no usable
report. The page checks the returned bytes against the engine digest and
matches the model, scenario, property and work limit before showing counts.
This detects changes in transit. It cannot authenticate the engine.

Try the [Rollback model](../examples/rollback/rollback.model). Supply
its text as `source` and compare `reorderable` against `fifo` in
`behavior` mode for `ConvergedWhenQuiescent` with `work_limit` set to
`"5000000"`. Expect a blocked path and an independent `holds` result.
Replay `report.baseline.replay.trace` with the same source and allowance.
Look for four actions in `report.witness.steps`. If you reverse the
scenarios, FIFO has no baseline violation to replay.

To see where FIFO stops the original execution, keep the same comparison
inputs, pass the saved trace as `baseline_trace` and set `state` to
`report.assessment.path.blocked_step.call`. State zero is the initial
state. State one follows the first call. Inspect `report.selected_state`
for the incoming call and baseline values. At the blocked call,
`alternative_reached` is false. Go back one state to compare the two
designs before the call. A null reachability value means the report
does not establish whether the alternative reached that position.
Each request has its own work allowance.

The source limit is 256 KiB of UTF-8. Each selection name may use 64 KiB.
The response limit is 64 KiB. The default check summary omits traces. Contrast
can return trace text and replay can return concrete witness states.
Oversized responses return `output_limit` in place of the report.

For summaries, the worker computes a digest over the exact request and
its answer. The page checks that digest before returning the answer.
A mismatch returns `execution_error`. This catches a reply for the wrong
scenario or a changed verdict in transit. It cannot verify the worker
itself. Replay witnesses independently against the original model.

A checked outcome describes only the finite scope in the response.
A cutoff, diagnostic, output limit, timeout, cancellation or unavailable
worker gives no definitive conclusion. Contrast status `complete` means
the comparison finished. Inspect each outcome before judging the design. Only one tool call can run at
a time. Other calls return `busy`. A worker times out after 30 seconds.

### Follow a write back to the model

In Fencing, check `NoStaleWrites` in `VolatileFence`. Choose state 5.
**Show assignment to stored** takes you to the update in `restart()`.
It clears the resource’s fence. Choose **Back to step 5**. At state 6,
follow **Show assignment to stale** to see how the resource accepted
Alice’s older token. The witness tells you which values changed. The
source shows the rule that computed each update.

The action link takes you to its declaration. Use the previous and next
call buttons to compare repeated calls in this witness. A relational
action describes allowed outcomes directly, so it has no assignment
links. Editing the source retires the links until you check or replay
again.

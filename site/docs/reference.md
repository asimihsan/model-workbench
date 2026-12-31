# Language and interfaces

The model language supports signatures, enums (including variants with payloads, `enum Cursor { NoCursor, At(Pos) }`), records, sets, total maps, relations, bounded sequences, typed functions, facts, predicates, guarded assignments, and explicit two-state relations.

A set filter can use a set, a signature, an enum or `Bool` as its domain. For example, `{ c in Channel | eligible(c) }` evaluates eligibility for each channel in scope.

Dot joins match the last column of the left relation to the first column of
the right relation. The result drops those two columns and includes each
remaining tuple once. For example, `subscriptions.routes` joins account-to-group
subscriptions with group-to-endpoint routes. `a.subscriptions.routes` returns
the endpoints for account `a`. A record on the left still selects its field.

The [worked examples](examples.md) supply executable syntax. The repository's `semantics.md` is the authoritative semantic specification; `crates/syntax/src/model.grammar` is the grammar. Rustdoc documents the public library API.

See [model syntax](model-language.md) for declarations, expression
precedence, scenarios, action forms, and executable ordering checks.

## Built-in types and functions

See the [built-in reference](built-in-functions.md) for collection
types such as `Seq<T, N>`, all built-in calls, and an executable
example that distinguishes FIFO delivery from membership in a queue.

## Operations

| Interface | Operations |
| --- | --- |
| CLI | `check MODEL --scenario S --property P`, `check MODEL --all [--trace-dir DIR]`, `replay MODEL TRACE`; a single `check` and `replay` take `--mermaid PATH` with `--diagram-style`, `--lane`, `--caption` and `--diagram-detail` |
| Rust | `prepare`, `describe`, `check_with_options`, `check_instance_with_options`, configuration/trace encoding, `replay`, `witness_mermaid`, `decode_diagram_style` |
| JSON/WASM | `describe`, `resolve_bundle`, `check`, `check_pinned`, `check_verified`, `replay`, `replay_diagram`, `contrast`, `continuation` |
| JSON/WASM with model sessions | `recording_response`, `recording_continuation` |
| JSON/WASM with branch observation | `invariant_coverage`, `pending_coverage` |
| Browser and shared safety builds | `study_safety_batch` |

The browser uses the experimental `study_safety_batch` operation for up to
eight declared checks. Omitting `solver` preserves exhaustive checking.
Use `"solver": "auto"` for a group of state or transition invariants.
Explicit `"owned"` is unsupported. Each check keeps its own work allowance
and solver selection. Set `share_safety` to true to request shared traversal.
The `shared_groups` count reports groups accepted by the shared checker,
including those that reach a limit during setup. Zero means the checks ran
independently. Clear **Share exploration across compatible safety checks**
to run each check separately.

Set `include_instances` to true to request
the saved configuration as `instance_artifact` on rows with an instance.
The default omits the file. Its bytes count toward the 8 MiB row budget
across the group. If the encoded rows exceed that budget, the wire returns
`ok: false` with `error.kind: "cutoff"` and `error.limit: "output_bytes"`.
No rows are returned. A search that exhausts its work allowance instead
keeps the affected row with a `cutoff` verdict.

`describe` returns source-ordered **scenario/property/kind associations**, not independent name lists, each with the outcome its `expect` clause declares, when it has one. It validates declarations without searching or claiming full expression type validation. A selected check performs semantic elaboration.

For runnable workflows, see the [task guides](how-to.md). The [report format index](report-formats.md) lists the CLI schemas and their result fields.

A successful wire replay returns `trace_sha256` for the exact UTF-8
bytes of the request’s `trace` string. This identifies the bytes used
for replay, including whitespace.

Every wire work limit and 64-bit statistic is a decimal string. JavaScript callers can use `BigInt` without losing precision. Requests reject unknown fields and malformed artifacts.

(fairness-contrast-json)=
## Fairness contrast JSON

See the how-to guides for [fairness contrast](how-to.md#explain-what-rules-out-a-counterexample)
and [behavioral contrast](how-to.md#follow-a-failing-schedule-under-another-policy).

`model-workbench contrast MODEL --property P --baseline A --alternative B --json`
emits `model-workbench/contrast/v1`. The two declared temporal checks use the
same ordered scope and complete assignment. A saved `--instance` can supply
that assignment. A `--baseline-trace` must identify that exact baseline.

| Path | Meaning |
| --- | --- |
| `baseline.result`, `alternative.result` | Ordinary search results. A supplied baseline or an unstarted search has a null result. |
| `baseline.replay`, `alternative.replay` | Verification status and, for verified traces, the SHA-256 digest of the original bytes. |
| `baseline.replay.publication`, `alternative.replay.publication` | Per-file outcome for `--trace-dir`. A saved trace includes its relative name and SHA-256 digest. A failed save includes its diagnostic. |
| `assessment.disposition` | `survives`, `excluded_by_fairness`, or `no_baseline_violation`. An unfinished assessment has a null disposition. |
| `assessment.loop` | The trigger, loop start, number of loop positions and closure for the verified baseline lasso. |
| `assessment.fairness.rejected` | All distinct rejecting obligations in first-grounded order. Counts cover the full loop. At most 32 rules have position samples of up to 128 positions each. |
| `stages` | Stage statuses and decimal work charges. An interrupted stage may have an unknown charge, shown as null with `work_is_lower_bound` set. |

With `--mode behavior`, the property is a declared invariant or temporal check and both
scenarios have fixed bindings and the same state and action layout. The
assessment reports completed calls, the first changed state and property
truth, and any blocked call with its typed arguments and source state. A
scheduled relational action produces an unsupported diagnostic. States are
numbered from zero and calls from one.

For a projected lasso, `assessment.loop.closed` records closure after one
traversal. `assessment.property` records the original grounding, the
trigger's truth and the first response at or after the trigger. A closed
loop can have fairness findings alongside an absent trigger or a response.
An open loop reports `loop_open` and leaves further repetitions unresolved.
Its closure difference compares the alternative's loop entry and closing
destination.

The alternative verdict comes from an independent check. Exit 0 means the
analysis completed, exit 2 means an error, and exit 3 means a cutoff. A
publication error takes precedence over a cutoff. The envelope's status
continues to describe the semantic analysis.

(distinguishing-schedules)=
### Distinguishing schedules

Use `contrast --mode distinguish` with one baseline, one alternative
and a declared state invariant. Both scenarios must fix all constants,
share one unique safe initial state and have compatible state and action
layouts. Every action must use a deterministic guarded update. The
[parcel example](how-to.md#distinguish-failures) shows both directions.

The search follows the same grounded calls in both scenarios. It stops a
path at the first baseline failure. An earlier alternative failure rules
out that path even if the alternative later recovers. Once the alternative
blocks a call, only the baseline continues. Breadth-first order gives a
shortest distinguishing schedule by call count.

Use `--pair-limit N` to cap the number of retained safe pairs, including
the starting pair. Use `--value-limit N` to cap the number of logical
value nodes retained in pairs and predecessor arguments. They default to
100,000 pairs and 1,000,000 nodes. A zero allowance is valid. Exhausting
either limit yields a retention cutoff. The limits count retained search
data. Process memory in bytes is a separate resource. Both options
require `--mode distinguish`.

With `--json`, read `model-workbench/distinguishing-schedule/v1`.
Generate its schema with
`mise run schemas:generate -- schedule.json distinguishing-schedule-v1`.

| `result.status` | Interpretation |
| --- | --- |
| `distinguished` | `result.witness` failed strict safety checking on the baseline and replay confirmed the violation. Read `result.verification.assessment.disposition` for `blocked` or `no_violation_on_path`. |
| `exhausted` | No distinguishing schedule exists in this direction within the selected model. Shared failures remain possible. |
| `cutoff` | `result.phase` names the unfinished search or verification stage. No distinction or absence claim follows. |
| `error` | Read `result.diagnostic` before interpreting the investigation. |

The nested contrast report takes the baseline trace as supplied evidence.
Its independent alternative check can fail or run out of work after the
schedule has been verified. Inspect its own status and verdict. Use
`--trace-dir DIR` to save verified traces. Exit 0 means complete analysis,
2 means an error including publication failure and 3 means a cutoff.

The search and verification share `--work-limit`.
Add `progress.search_work` and `progress.verification_charge` for the
charge. A failed replay with unknown cost reserves the remaining work.
The `shared_failures` count covers examined edges that fail simultaneously,
not every possible history.

### Distinguishing temporal executions

Use `contrast --mode distinguish-temporal` to search for a fair loop
that violates a response property under the baseline policy and is
excluded under the alternative. Both scenarios must have fixed
compatible bindings, guarded updates and one unquantified response.
The baseline must have a unique initial state.

For the commands below, [use the CLI from your checkout](getting-started.md#session-cli).

```sh
traces=$(mktemp -d)
model-workbench contrast examples/outcome-inventory/service_desk_closure.model \
  --mode distinguish-temporal --property NextCustomerServed \
  --baseline TryFirst --alternative Flexible --prefix-limit 1 --loop-limit 2 \
  --trace-dir "$traces"
```

Both policies admit permanent closure. The search finds a different
failure: repeated attempts with an unusable key. In `Flexible`, deferral
is continuously enabled and never occurs in that loop, so weak fairness
excludes the execution. The independent check of `Flexible` still
reports its closure failure.

Prefix and loop limits default to four steps each. The prefix can
be empty and the loop must contain at least one step. The two limits
can total at most 64 steps. `--value-limit` bounds the logical values
retained on a candidate path, including action arguments. It defaults
to 16,384. Search, replay and the independent alternative check share
`--work-limit`.

With `--json`, read `model-workbench/distinguishing-lasso/v1`. A
`distinguished` result contains the witness and a separate contrast
report with its checked replay, alternative assessment, and independent
verdict. A `bounds_reached` result means that the configured search
finished without a verified distinction. Open alternative loops can
remain unresolved. A `cutoff` identifies an unfinished phase. The
command exits 3 on cutoff, including a cutoff of the independent check
after a distinction was verified. Exit 2 reports a diagnostic, and
exit 0 reports completed analysis.

Use the original model and the saved baseline trace together with
`model-workbench replay`. The protocol decoder checks report
consistency. Rust consumers can use `matches_replayed_baseline` with
the replayed selection, witness, lasso and source and trace digests to verify that
the report describes the saved execution. Generate the JSON Schema with
`mise run schemas:generate -- lasso.json distinguishing-lasso-v1`.

(model-quality-reports)=
## Model quality reports

With `check --all --quality`, multiple selected scenarios for a
behavioral guarantee share a summary of the named actions observed
in their checks. It uses the original searches and their work
allowances. An expected violation still counts as a failing scenario
for this summary.

The summary considers every scenario represented by the selected
checks. Its `scenarios=` list names those with a check for the
guarantee. Each remaining scenario counts as undeclared and leaves
negative coverage findings unknown. The report names up to eight
scenarios missing that check and indicates how many others remain.
A positive observation remains evidence.

Each explicit scenario filter must match at least one selected
declaration. To inspect gaps in a sparse set of checks, include the
properties that keep the relevant scenarios in scope. See
[Find an undeclared check in a scenario](how-to.md#find-an-undeclared-check-in-a-scenario).

| Finding | Meaning within the selected scenarios |
| --- | --- |
| `observed_passing` | An action ran in a scenario where the guarantee held. |
| `only_failing` | An action ran in a violating scenario. All passing scenarios were checked exhaustively for that action, and none exercised it. |
| `absent_from_passing` | No passing scenario exercised the action. The selected checks yielded no observed example in a violating scenario. |
| `unknown` | There was no passing scenario, or a missing observation, diagnostic or cutoff prevents a conclusion about action absence. |

Violating checks can stop at the first counterexample. The summary
cannot infer action absence in those scenarios. A named action may
count as observed even when it preserves the model state.

When the summary has an example, `observed_passing_in` or
`observed_failing_in` names the first scenario of that kind among the
selected checks in declaration order. The checker observed the action
during exploration. The action may be absent from the saved
counterexample. A failing example can accompany `coverage=unknown`
when another scenario's incomplete check prevents a conclusion.

### Action activity during a pending response

For supported temporal checks, `--quality` also reports named actions
whose source state can be reached while a response is owed. The trigger
and response use the same grounding throughout that history. The
report combines observations across groundings. An action argument
need not name the entity with the pending response.

The `named` count includes each named graph edge once per response
grounding and initialized instance. It can exceed the ordinary action
count. The `discharging` count records the edges that discharge the
obligation. An action that first
establishes an obligation counts only if some execution already owed
that response at the start of the action. A trigger and response
satisfied together create no pending interval.

An observed action establishes a possible finite history. It gives
no scheduling guarantee. A complete observation can establish an
absence within the selected scope. `outside_pending_only=true`
means the action ran somewhere in the completed exploration and never
started on a reachable history with the response still owed. This can include an
action that first creates the obligation or one that occurs after it is
discharged.

Cutoffs and early termination leave unobserved actions unknown.
When a cutoff interrupts a temporal
search, `temporal_cutoff_phase` names the active phase if available.
`graph_complete=true` means the active instance's reachable graph
finished construction. Response coverage can still be incomplete.
Tables exceeding 4,096 pairs of response clauses and actions are
unavailable. Quality observations use the original search and work
allowance.

The [quality guide](how-to.md#check-model-quality) runs a trigger probe
on Print Shop and shows the manifest for a fault probe.

With a `model-workbench/quality-probes/v1` manifest,
`quality MODEL MANIFEST [--work-limit N]` emits
`model-workbench/quality/v1`. Probes share the work allowance and run in
manifest order. Trigger coverage reports observed binding counts. An absent
trigger requires an exhaustive scan with a nonempty initialized binding
population, and an unreachable fault requires a completed reachability
check. An event finding comes from strict replay and uses the actual
recorded label and typed arguments. Witness call indices start at one.

An incomplete probe carries a diagnostic and retains available evidence.
If strict replay stops without a reported charge, total work is a lower
bound and later probes stay unstarted. Exit 0 means the probes completed,
exit 2 means an error, and exit 3 means a cutoff. Findings such as a missing
witness event are reported in the JSON.

Use `model-workbench/quality-probes/v2` to add an expectation to a trigger
probe. The manifest must contain at least one expectation.

```json
{
  "schema": "model-workbench/quality-probes/v2",
  "probes": [
    {
      "id": "orders",
      "scenario": "RoutineInspection",
      "property": "AllOrdersPrinted",
      "probe": {"kind": "trigger"},
      "expect": {"kind": "holds_with_all_pending", "bindings": "2"}
    }
  ]
}
```

Run this manifest against Print Shop. It requires the property to hold
and every one of the two job bindings to have a reachable state where
the trigger is true and the response is false. The count is a positive
decimal string. The check needs one initialized instance and one response
clause. An explicit pin scopes the expectation to one instance.

The `holds_with_entity_pending` expectation uses a `projection` object
with `sort`, `entities`, `map`, `pending`, and `completed`. Name the
whole population of the one outer atom binder in `entities`. Supply
two distinct typed values using the same value encoding as an instance
binding. The trigger and response must compare a direct lookup in the
named state map with those values. The bound entity must supply the key
in both comparisons. The check also requires one fixed or pinned
initialized instance and a pending state for every binding.

The `entity_projection` evidence reports `matches` or `mismatch` and
lists the observed key, map, value, and omitted entities separately for
the trigger and response. These are projection observations. The trigger
scan keeps its own aggregate pending counts. A completed check whose
counts pass but whose projection differs reports `entity_projection_mismatch`.
An unsupported expression leaves the expectation unresolved and
supplies a diagnostic.

The `model-workbench/quality/v2` result adds `expect`, `judgement`, and
`reason` to each row. A completed probe can have an unmet expectation.
Descriptive rows have null values for these fields. Exit 2 still takes
precedence for errors, then exit 1 for an unmet expectation, then exit 3
for incomplete work. The original findings and counts remain in the
evidence.

(branch-coverage-probes)=
### Branch coverage probes

A `model-workbench/quality-probes/v3` manifest can select one conditional,
match, or implication in a declared invariant. Use `branch` as the probe
kind and provide the model's `source_sha256` and the expression's `start`
and `end` byte offsets. The range includes the start and excludes the end.
The digest binds the selection to the exact source. A stale digest or a
range that does not select an entire supported expression produces a
diagnostic.

Use `holds_with_visited_arms` with an `arms` array of distinct, zero-based
indices. A conditional numbers the then arm as 0 and else as 1. A match
numbers arms in source order. An implication numbers a false condition as
0 and a true condition as 1. The expectation requires a holding invariant
and at least one runtime entry into each named arm in the chosen scope.

The result uses `model-workbench/quality/v3`. Its branch evidence includes
`arm_count`, `entered_arms`, and `exhaustive`. An early violation can
provide visits and fails a holding expectation. Only a completed,
initialized check establishes that a required arm was never entered.
A work cutoff can report visits and leaves the expectation unresolved.

## Action invariants

Use `action invariant` to check a condition on every legal named transition.
Unprimed variables denote the source state. A primed variable denotes the
destination. For example, a device at position `N1` must stay there on
its next action.

```text
action invariant NeverBack = position == N1 implies position' == N1
check NeverBack in Proposed
```

The checker visits every grounding of each named action, including named
actions that leave the state unchanged. The expression reads the two
states. Action parameters are local to the action declaration. A failed
check records a path whose final edge violates the expression. Ordinary
replay checks that edge against the model and evaluates the expression
again. A cutoff leaves the claim unresolved. In batch JSON, the query kind
is `transition_invariant`. Readers that validate query kinds should accept
this value for the new declaration.

## Safeguard sensitivity

`sensitivity MODEL --scenario S --rules RULE,... --property P` checks the
baseline and each single rule removal. Select a state invariant, an
action invariant, or a temporal property. Repeat `--property` to select
more checks. Add `--pairs` for every unordered pair and repeat `--scenario` to
compare operating conditions. Reports support up to 512 cells. Each scenario
must bind every constant, and selected rules must be
enabled Boolean constants. A temporal comparison requires the grounded
fairness calls to be independent of the removed rules.

The total `--work-limit` and the per-result `--cell-work-limit` cover search
and replay. Each defaults to five million work units. The command orders
rules and properties by name. Exit 0 means every check completed and held.
Exit 1 means a violation, exit 2 means a diagnostic, and exit 3 means a
cutoff or incomplete evidence. A diagnostic takes precedence over a
violation, and a violation takes precedence over a cutoff. An unchecked
cell is reported as unstarted.

Use `--jobs N` to run native sensitivity checks with up to eight workers.
Each worker needs a full per-cell work allowance before running alongside
other cells. When the remaining allowance is too small, Workbench checks
one cell at a time. To run two cells together, the remaining
allowance must cover twice the per-cell limit. Reports, witnesses,
and charged work follow the same order for every worker count.


For rule removals, `--json` emits `model-workbench/rule-sensitivity/v4`.
The `rule_removals` summary compares each single or paired removal with
its own baseline. It reports changes to selected verdicts, trigger
observations and fault activation. An unchanged finding requires
completed evidence for every applicable comparison. A changed result
can coexist with unresolved comparisons. The summary's `complete`
field records whether all comparisons finished.

An unchanged finding applies to the listed scenarios, properties and
work limits. It can coexist with different executions or a change to
another property. For example, removing stale-notice rejection may
leave the final displayed notice correct while allowing an older
notice to appear between two deliveries.

Generate the summary schema with
`mise run schemas:generate -- OUTPUT.json rule-removals-v4`.
Use `--json-v1` for `model-workbench/rule-sensitivity/v1`, which retains
the previous rows without the baseline summary. Each row identifies
the original and derived sources and the selected overrides.
With `--trace-dir DIR`, Workbench creates the directory if needed and
checks that it can write there before searching. It saves verified
witnesses alongside their exact derived model. Use that model for
ordinary replay. A violation stays visible when its replay allowance
runs out or saving encounters a later error. The command preserves
existing evidence files.

For each property, a joint violation means the baseline and both singles
hold while the pair fails. A masked violation means the baseline and pair
hold while a single removal fails and the other single completed. A
completed temporal check may also report that no trigger was observed.

Use `--activation-invariant NAME` to check whether a specific fault was
exercised. Write a state invariant that asserts the fault has yet to
occur. For example, `FaultAbsent = not acceptedStaleRequest` detects
a reachable state in which a stale request was accepted. Its violation
reports an exercised fault, while a complete check that holds reports
an unexercised fault. Cutoffs and unavailable checks cannot establish
absence. The JSON cell reports this separately as `fault_activation`
and includes ordinary replay evidence when available.

Repeat the flag to check additional activation invariants. Each probe
uses the same total and per-cell work limits as the guarantees. The combined property count and matrix limits apply.
An exercised fault does not change the command's exit status to a
guarantee failure. Evidence and work cutoffs still affect exit status.

### Check what a display showed along the way

With two carriers, a later notice can arrive before an earlier notice.
The [Ordered Notices model](https://github.com/asimihsan/model-workbench/blob/main/examples/ordered-notices/ordered_notices.model)
checks both monotonic display and the version shown after settlement.
Try removing stale-notice rejection and the second carrier separately
and together.

```sh
model-workbench sensitivity examples/ordered-notices/ordered_notices.model \
  --scenario TwoCarriers --rules rejectStale,secondCarrier --pairs \
  --property NeverShowOlder --property FinalNoticeIsLatest
```

Removing stale-notice rejection lets the display show the later notice
and then the earlier one. Removing the second carrier prevents that
order, so it masks the failure when both rules are removed. The final
version remains correct after settlement. The `SettledAfterReversal`
reachability check demonstrates that settlement can restore the latest
notice in the very execution that showed an older notice.

Use `compare` to check the authored scenarios independently.

```sh
model-workbench compare examples/ordered-notices/ordered_notices.model \
  --property NeverShowOlder --scenario TwoCarriers --scenario Unguarded
```

### Sweep a scenario parameter

Use `--sweep NAME` with one or more `--value VALUE` arguments to
compare settings of one bound Boolean or fieldless enum constant.
Each scenario contributes its baseline once, then the remaining
values in the requested order. Other bindings, scope and grounded
fairness arguments stay fixed. If the selected constant can change
a fairness argument, the sweep rejects the change.


```sh
model-workbench sensitivity examples/packing-receipt/packing_receipt.model \
  --scenario CleanOne --scenario MixedOne \
  --sweep capacity --value One --value Two --value Three \
  --property ReceiptAfterPacking --property BatchReceiptAfterPacking \
  --activation-invariant BatchNeverOpened --json
```

The stray-receipt fault makes the overall packing guarantee fail at
every capacity in `MixedOne`. The batch-specific action invariant
isolates a separate defect at `Two`. At `One`, the batch activation
probe is unexercised because the model uses serial packing.

Sweep JSON uses `model-workbench/rule-sensitivity/v2`. Each row carries
the typed parameter, the effective configuration and a recipe bound
to its source. With
`--trace-dir`, replay a saved witness using its corresponding derived
model. Sweep and rule-removal runs use the same total and per-cell
work allowances. Run them separately. Rust callers constructing a
removal-only `RuleSensitivityRow` set `effective: None`. Destructuring
with `..` keeps patterns independent of additional report fields.

### Compare every safeguard subset

Use `--rules … --subsets` to compare every combination of the selected
Boolean safeguards across all requested environments and guarantees.
Other bindings and assumptions stay fixed. The baseline is checked
first in each environment, followed by settings with more rules
removed and then by lexical removal order. The operation rejects a
plan with more than 512 checks, including activation probes. It uses
the same total and per-check work allowances as pair mode.

The summary lists enabled and removed safeguards. A sufficient setting
holds for every requested guarantee in every requested environment.
A failing setting violates at least one guarantee. Activation probes
remain separate. The absent-trigger count shows how many guarantees
held without a trigger.

A minimal sufficient setting holds and every proper subset of its
enabled safeguards fails. A maximal failing setting has a verified
counterexample and every proper superset of its enabled safeguards
holds. The comparisons used to establish either claim must be
complete. The engine checks all proper inclusions within the requested
rule universe, since removing a safeguard can hide a failure.
Other safeguards may exist outside that universe.

With `--json`, subset mode emits
`model-workbench/rule-sensitivity/v3`. It retains the per-scenario
rows and adds `subsets` containing the selected rule and guarantee
names and one policy entry per subset.

Each entry records the completed
and expected guarantee counts, the row positions for its environments
and any verified counterexample's zero-based row and cell positions.
A policy can show a known failure even when a different check is
unresolved. The two boundary flags certify only conclusions supported
by complete comparisons.

`--trace-dir` saves the precise derived
model and verified trace for replay. Generate the policy summary's
JSON Schema with `mise run schemas:generate -- OUTPUT.json rule-subsets-v3`.

### Find minimal failing event sets

Which combinations of weather conditions can spoil a picnic? In the
[weather model](https://github.com/asimihsan/model-workbench/blob/main/crates/cli/tests/fixtures/weather_events.model),
rain can soak the picnic and wind can blow the food away. The guarantee
fails when both have happened. Run this from the repository root.

```sh
traces=$(mktemp -d)
model-workbench sensitivity crates/cli/tests/fixtures/weather_events.model \
  --scenario Everything --property PicnicGoesOn \
  --events rain,wind,ants,lateGuests --trace-dir "$traces"
```

Expect exit code 1. Of the sixteen settings, four allow a violation.
Only one failing set is minimal, `rain, wind`. The empty set, rain alone
and wind alone all pass. Replay the printed model and trace together
with `model-workbench replay MODEL TRACE` to see what actually happened.
An enabled switch permits an event. It does not prove that the event
occurred or caused the failure.

Use `--events` with fully bound Boolean constants. Each name defaults to
enabled when true. Write `sheltered=false` if false permits exposure.
The command tries both values for every selected switch and preserves
the other scenario bindings. It rejects changes to fairness dependencies.
Choose this mode separately from rule removal and parameter sweeps.
The limit is 512 cells across all settings, scenarios, guarantees and
activation probes.

Each scenario and guarantee gets its own result. A minimal failing set
requires a replayed violation and a holding result for every proper
subset. A violation with every selected event disabled gives the empty
minimum. An unrelated cutoff can leave a verified minimum in a partial
report. Unresolved smaller sets prevent certification. Review absent
triggers before relying on a holding result. Activation probes describe
separate executions and do not count as guarantees.

With `--json`, `model-workbench/event-sensitivity/v2` records the actual
Boolean assignments in each event matrix row's `identity.event_bindings`. The
`events` summary lists switch polarities and groups results by scenario
and property. Each minimum points to a zero-based row and cell. A group's
`complete` flag covers that guarantee across all settings. Generate the
summary schema with
`mise run schemas:generate -- OUTPUT.json event-subsets-v1`.

When you select several scenarios, the report also compares each pair
for each guarantee. The `event_comparisons` field points to rows with
the same Boolean event assignments. A finding that only one scenario
violates requires a completed holding result on the other side and
an independently replayed violation. A cutoff, diagnostic or incomplete
replay leaves the pair unresolved. The text report prints the differing
settings and counts unresolved ones.

Compare the matched settings before interpreting changes in minimal
failures. In the garden, the scenario without a shed can fail without
hail. Adding a shed allows watering without hail, so the minimal
failing set changes even though adding the shed improves that setting.

Generate the comparison-field schema with
`mise run schemas:generate -- OUTPUT.json event-comparisons-v2`.
Use `--json-v1` for the previous report without matched comparisons.

### Vary an enum and Boolean events together

Repeat `--value` to choose alternatives from one fieldless enum. The
following comparison varies cover and hail while keeping access to
the shed as the policy difference.

```sh
model-workbench sensitivity examples/outcome-inventory/garden_cover.model \
  --scenario Shed --scenario NoShed --property BedIsWatered \
  --events hailPossible --sweep cover --value Canopy --value Open
```

Each row has one cover value. Each cover gets its own Boolean matrix,
minimal failure sets and matched comparisons. The report retains the
original scenario settings even when their cover value was omitted
from the sweep. Here the shed scenario retains its original `Indoor` setting.

With `--json`, `event_parameter.baseline_rows` points to those
original settings in scenario name order. Matrix rows use identity version
5. A separate baseline row uses identity version 2 and records its original
bindings in `effective.bindings`. The minima per enum value appear in
`event_parameter.settings[].groups` instead of `events.groups`.
Generate the parameter-field schema with
`mise run schemas:generate -- OUTPUT.json event-parameter-v2`.
The 512-cell cap includes all enum alternatives and baseline checks.
Combined sweeps require the current JSON format.

### Compare hypothetical lost effects

Use `--mutate-effects` to compare the baseline with each individual loss
and with the loss of a whole group of related writes.

```sh
traces=$(mktemp -d)
model-workbench sensitivity examples/outcome-inventory/grouped_effects.model \
  --scenario TryFirst --scenario Flexible --property NextCustomerServed \
  --mutate-effects --trace-dir "$traces"
```

In this example, the clerk records service and issues a receipt under
the same success condition. Either effect suffices. Losing both permits
a fair retry loop in `TryFirst`, so the command exits 1. The report
names the saved derived model and trace. Pass those two paths to
`model-workbench replay MODEL TRACE --explain-fairness`.

This discovery pass groups Boolean assignments within one named action.
Each assignment must use the same typed condition and retain its own
current value on the false branch. Eligible conditions use scalar
literals, reads, equality and Boolean connectives. Calls, quantifiers,
and conditions exceeding 32 expression levels or 256 expression nodes
are outside the discovery pass.

Each derived model evaluates the selected original expressions and
keeps the previous values of the chosen targets. The model retains the
action guard, bindings, other updates and fairness assumptions. The
result describes a hypothetical modeled loss. Establish separately
whether the implementation can lose these effects.

The usual work and cell limits apply. A cutoff or unstarted cell leaves
that result unresolved. The mode takes its own scenario and property
selection. With `--json`, `model-workbench/effect-sensitivity/v1` records
the action and targets in `identity.effect_suppression` for each derived
row, together with source digests and available replay evidence.
Generate the selector schema with
`mise run schemas:generate -- OUTPUT.json effect-suppression-v1`.

(inspect-property-reads-and-influence)=

## Inspect a property's reads

Use `inspect-property` to list the possible reads in a declared
property and show the types of its model bindings.

```sh
model-workbench inspect-property examples/ordered-notices/ordered_notices.model \
  --scenario TwoCarriers --property NeverShowOlder
```

For an action invariant, a current-state read observes the source of an
edge and a next-state read observes its destination. Helper reads
come from the body of a called function or predicate. Eager arguments
remain reads at the call site. Temporal trigger and response reads
appear separately.

The type inventory keeps nested types visible. For example, in
`TotalMap<Person, Set<Person>>`, each mapped set loses order and
multiplicity. Whether those details matter depends on the guarantee
being specified.

The report includes possible reads in short-circuited expressions.
An observation gives no evidence about whether a branch executes on
reachable states. The inspection does not search or assign a quality
judgement.

For behavioral properties, add `--influence` to follow possible inputs
through action guards and writes. A guard can determine when a property
field changes even if the property never reads the guard's fields.
The report lists the initializer and facts separately. When an action
uses a relation to describe its result, the report includes the whole
relation because the constraints may couple several fields.

```sh
model-workbench inspect-property examples/ordered-notices/ordered_notices.model \
  --scenario TwoCarriers --property NeverShowOlder --influence
```

Influence inspection reports possible dependencies. Verify reachability,
causation and diagnostic behavior separately. It leaves structural and
temporal influence unknown. If the work allowance runs out, the report
marks influence unknown and the command exits with status 3. The read
and influence passes share the requested allowance. The influence pass
uses at most 65,536 units. Whole-model preparation has a separate
compiler limit. The work counters exclude preparation.

With `--influence --json`, the `model-workbench/property-influence/v1`
report contains the ordinary observation report under `observations`.
Generate its schema with `mise run schemas:generate -- OUTPUT.json
property-influence-v1`.

Use `--json` for `model-workbench/property-observations/v1` and
`--work-limit` to bound expression analysis. An unfinished section
reports unknown in place of a partial list. Exit 3 indicates a
cutoff and exit 2 indicates an unsupported expression or invalid
request.

Expression analysis can also stop at a nesting depth or active-frame
limit. Inspection names the limit and the affected section. An
ordinary check also points to the expression in the source. Raising
the inspection work allowance only helps a work cutoff.

## Shared source bundles

`bundle MANIFEST ENTRY` emits a standalone model from
`model-workbench/source-bundle/v1`. The manifest has a `sources` array. Each
source supplies an `id`, its complete model text as `source`, and an array
of dependency IDs as `requires`. The entry can contain ordinary model
declarations. Shared models can declare enums with fieldless variants.

Sources are data in the manifest. Resolution follows only the selected
entry's dependencies, visits siblings in ID order, and emits a shared
definition once. A missing dependency, cycle, or duplicate declaration
is an input error. Syntax and declaration diagnostics identify the source
ID and use byte offsets within that source when available.

The manifest admits up to 32 sources and the normal model source byte
limit applies to both the aggregate input text and the expanded model.
IDs use ASCII letters, digits, underscores or hyphens and have at most
64 bytes. The native command accepts up to two MiB of encoded manifest.

The expansion includes the identity of the selected entry, resolved
dependency graph, and exact source texts. Ordinary check and replay use
the exact expanded bytes. The native and WASM JSON gateway also accepts
`operation: "resolve_bundle"` with an `entry` and a `bundle` manifest.
The `resolved_bundle` response supplies the expanded `source` for use with
ordinary requests.

(bounded-refinement)=
## Bounded refinement

`refine CONCRETE ABSTRACT MAPPING` compares two selected scenarios. Each
scenario must bind every constant. Select one state invariant on each side
with `--property` and `--abstract-property`.

The command checks every reachable concrete initial state and named
transition. The projected initial state must be a legal abstract initial
state. Each concrete transition must map to the declared abstract action
or an allowed step that leaves the projection unchanged. Finally, wherever
the abstract invariant holds on a projected reachable state, the concrete
invariant must hold on the corresponding concrete state.

The mapping document has schema `model-workbench/refinement-mapping/v1`
and a `mapping` object.

- `fields` maps each abstract variable once using `concrete` and
  `abstract_field`. Sorts must match, including atom names and their order.
  Record and tuple components map by position.
- `actions` maps each concrete action once. A target with `kind` equal to
  `stutter` permits only an unchanged projection. A `named` target specifies
  the abstract `action`, its `arguments` in declaration order, and whether
  `allow_stutter` permits an unchanged projection instead.
- Each argument has a `kind` and a `name`. The kinds `source_field` and
  `target_field` read concrete state variables. The kind `action_argument`
  reads a concrete action parameter.

`--json` and `--json-v1` emit `model-workbench/refinement/v1`. Exit 0 means
all three obligations hold within scope. Exit 1 means at least one fails.
Exit 2 means a diagnostic. Exit 3 means a work or evidence size limit.
Check the abstract invariant independently to establish that it holds.
These obligations cover safety transfer and leave progress and fairness
unresolved.

When `--evidence-dir` names an existing directory, the command saves a
shortest concrete prefix for each failed obligation. Each file uses
`model-workbench/refinement-prefix/v1` and binds both model sources, selected
scenarios, invariants and the mapping. `replay-refinement` checks the
concrete prefix and recomputes the selected obligation against both sources.

(initialization-reports)=
## Initialization reports

When a behavioral safety or reachability check runs out of work during
initialization, the text report shows `phase=initialization` and
`initial_states_complete=false`. The count in `stored_initial_states`
covers only the interrupted configuration. This phase includes evaluating
the property on candidate initial states. Earlier configurations can
contribute to the overall state and edge counts. The active configuration
has yet to explore a transition. Batch summaries keep these details on the
query line. A fallback reason describes the chosen execution strategy.
It does not establish where the check stopped.

Rust callers can read the same count in `CheckReport::initialization_cutoff`
and Core's `InstanceReport::initialization_cutoff`. Use `None` when
constructing an instance report without a measured initialization cutoff.
Use `..` in patterns that ignore this field. The JSON formats remain unchanged.

Rust callers can inspect `CheckReport::initialization_fallback` after an
ordinary check. The Core `ExecutionInfo` also includes this field. Add
`initialization_fallback: None` or `..Default::default()` when constructing
a Core execution report. Add `..` to destructuring patterns that do not
use the field.

The check and batch v2 JSON reports include an optional
`result.evidence.execution.initialization_fallback` field. It identifies
requested enumeration, unproven expression totality, or insufficient
definitions for direct initialization. The field is absent when direct
initialization applies or a reason is unavailable. Rust callers who
construct the v2 protocol `ExecutionInfo` can set the field to `None`
when they have no fallback reason. The v1 output keeps its original
fields.

Direct initialization can produce more than one state. A parcel delivery
model can fix the contents of two maps and leave the closing day and van
readiness open.

```text
closedDay in {Monday, Never}
and vanReady in {true, false}
and (vanReady implies closedDay == Monday)
```

The first two conditions describe each field's possible values. The
last leaves three admissible combinations. The checker visits candidate
states in domain order and evaluates the full initial predicate for each.
A finite choice uses a set literal for a Boolean or atom variable in a
top-level conjunction. Its values can depend on constants. The checker
must independently define every other field and establish that predicate
evaluation is safe across the domain. Compare with the full search on a
small scope using `--execution enumerate`.

For a total-map initializer, use an explicit mapping with one distinct
literal key per entry or define the entries with `all k in Key`.
The checker can use enumeration when it cannot certify a complete,
independent map definition. This can occur with computed keys or with
map entries that depend on other state fields. Run the
[ten-key example](https://github.com/asimihsan/model-workbench/blob/main/examples/map-initialization/map_initialization.model)
with `model-workbench check examples/map-initialization/map_initialization.model --all`.

## Enums with payloads

| Form | Meaning |
| --- | --- |
| `enum Cursor { NoCursor, At(Pos) }` | Variants with zero or more fields, each `Bool` or an enum |
| `At(p)` | Construct; literal arguments make a literal, usable in `bind` |
| `c is At` | Test the variant |
| `match c { NoCursor => e1, At(p) => e2 }` | Read the payload; every variant exactly once |

A payload enum is flattened before the search: `Cursor` has the atoms `NoCursor`, `At(P0)`, `At(P1)` and `At(P2)`. Every atom's name is its canonical spelling, with `", "` between fields, and configurations and traces must use it exactly. Diagram-style `values` keys match whole atom names, so `At(P1)` needs its own key. An enum may have at most 4,096 values. `match` and `is` are reserved words. `semantics.md` gives the exact rules.

## Scenario reuse

`scenario Child extends Parent { ... }` inherits the parent's bindings, scopes and assumptions. The child's own `bind` or `scope` replaces an inherited one for the same name; assumptions accumulate. An unknown parent or a cycle is an input error for the whole model. Reports and traces record the child's effective bindings, so a trace of an extended scenario replays like one of the scenario written out in full. `semantics.md` gives the exact rule.

(expected-outcomes)=
## Expected outcomes

A query may end with `expect WORD`, naming the verdict it should reach. Each kind of query accepts two words:

| Query | Words | Verdict line |
| --- | --- | --- |
| `check I in S` | `holds`, `violation` | `verdict=holds`, `verdict=violation` |
| `find reachable P in S` | `found`, `unreachable` | `verdict=found`, `verdict=unreachable` |
| `find instance P in S` | `found`, `not_found` | `verdict=instance-found`, `verdict=instance-not-found` |
| `check P in S` without steps | `holds`, `violation` | `verdict=holds`, `verdict=violation` |

In a model with no state variables, actions or `init` declaration, an
`invariant` checks every arrangement admitted by the facts and selected
scenario. A violation gives a complete configuration that can be saved
with `--instance-out`. No execution trace is produced. Inconsistent facts
produce a no-instance diagnostic. A cutoff leaves the claim unresolved.

Any other word is an input error that names the two words that fit, whichever query is checked. The clause changes only how the verdict is judged, never the search or the witness. It claims a verdict over every admissible instance, so a check of one pinned configuration (`--instance`, JSON `check_pinned`) is not judged.

With a clause, `check` prints `expect=VERDICT met`, `unmet` or `unresolved`, in the verdict line's words. It exits 0 when the verdict is the declared one and 1 when it differs, and names the query on stderr. Declaring `expect holds` on the deliberately broken Print Shop scenario would report `expectation failed: check NoSkippedPage in LateBookmark expects holds, got violation`.

A cutoff is unresolved and exits 3. Without a clause, exit statuses are as before: 0 for holds, found and instance-found, 1 for the other verdicts.

The Rollback and Durable Inbox examples keep their unannotated queries, so an observed violation still exits 1. Print Shop declares expected outcomes for its teaching checks. Adding an expectation in your own model changes how the CLI judges the verdict.

`check MODEL --all` runs every declared query in source order and prints one line per query, with its verdict, work and states, and a summary: `queries=7 ok=7 failed=0 cutoff=0 errors=0 with_expect=7`. A query passes as a single `check` of it would. A query that cannot be checked prints `error` and its diagnostic on stderr.

A temporal check visits admissible configurations within its work allowance.
One counterexample refutes the query. A holding result requires an
initialized fair graph for every admissible configuration. If exploration
completes without a violation and an admissible configuration has no initial
state, the check reports an error.

The run exits 2 if any query could not be checked or its witness could not be saved, otherwise 1 if any failed, otherwise 3 if any was cut off, otherwise 0.

Use `--trace PATH` to save a witness for replay. An existing file is
protected by default. Add `--replace-trace` to replace it atomically
when this check has a witness. Paths that resolve to an input file or
another requested output are rejected.

`--trace-dir DIR` writes each batch witness under the directory using
the [batch trace filename](report-formats.md#batch-trace-filenames).
A fresh witness replaces a previous trace at that path. If the new check has no witness, it reports an existing trace as
retained on stderr, and the JSON receipt says `unavailable`. Use the
current report's `saved` receipt and digest to identify fresh evidence.

With `--all`, repeat `--scenario` or `--property` to select declared
queries. Use text or unpinned `--json` for filtered batches. Use a single
check for `--trace`, `--instance`, or `--instance-out`.
See [Check a subset of declared queries](check-report-migration.md#check-a-subset-of-declared-queries).

A CLI built with the experimental `shared-safety-study` feature accepts
`check --all --share-safety` with automatic text or v2 JSON output. It shares
exploration within consecutive groups of up to eight state or action
invariants in the same fully bound scenario. Every row keeps the
ordinary work budget and trace format. Other queries run independently.

To measure reuse in that build, set `WORKBENCH_MEASURE_SHARING=1` for
an ordinary batch. After writing the report, the CLI prints one study
line to standard error. For example, two safety checks can follow the
same first transition before one finds a violation and the other
continues for one more step.

```text
sharing/v1 groups=1 queries=2 generated_edges=2 query_edges=3
```

`groups` and `queries` count accepted groups and their checks.
`generated_edges` counts physical named transitions in those groups.
`query_edges` adds the transitions each check reached. Here the first
transition served both checks. A group can generate zero transitions
when its facts conflict. Independent checks and fallback contribute
zero to all four counts. Legacy and reduced batches omit this line.
Measure elapsed time and memory separately.

Use `check MODEL --all --jobs 4 --json` to run independent checks
concurrently. The experimental option accepts one to eight workers
and supports automatic text, exhaustive quality text, and v2 JSON.
With `--quality`, each worker checks its query independently. The
CLI rejects combining quality with `--share-safety`. Query results,
quality observations, and trace publication stay in declaration order.
Each query keeps its own work allowance. Workers use separate search
memory, so total memory can grow with worker count. One job uses the
ordinary sequential path.

With `--share-safety`, a worker takes up to eight consecutive safety
queries in the same fully bound scenario. Inherited bindings count.
If any constant remains free, the scheduler can assign those queries
to separate workers. If a planned group fails a later eligibility check,
the worker checks the first query independently and can still share
the remaining queries. Groups finish independently,
and results and saved traces still appear in declared order.

If all queries fit in one group, extra workers stay idle. Try independent
workers for lower latency or sharing to save CPU time. With several
groups, workers can explore different scenarios at the same time.

If the output stream closes, the CLI reports an output error. Workers
stop between queries. A query or a shared traversal already running
can finish within its assigned work budget.


`describe` and the JSON `check` report carry `expectation`, the declared outcome spelled like `outcome`; `describe` omits it for a query without a clause, and `check` reports `null`.

To inspect several results from a structural existence query, use
`model-workbench enumerate MODEL --scenario S --property P --limit N`.
The page lists labeled configurations in deterministic order. A page
reports whether the search exhausted, found another match, reached a
resource limit, or had no admissible configuration. Use `--out-dir DIR`
to save the artifacts to a new directory. Pass the last saved artifact
as `--after INSTANCE` to continue. Workbench rechecks the cursor while
revisiting the earlier assignments, which count against the work limit.

### SAT-order enumeration

For a supported `find instance` query, add `--solver owned` to enumerate
labeled configurations with the native owned solver. It returns a
`model-workbench/owned-enumeration/v1` JSON report. Each configuration
is checked against the original model. A completed page distinguishes
a checked end to the result set from a checked contradiction in the
facts. The solver may reach a work or storage limit before it can
establish either conclusion.

```sh
model-workbench enumerate examples/flexible-paxos/quorums.model \
  --scenario Safe --property SingleFailureAvailable --solver owned \
  --limit 12 --out-dir page-1

model-workbench enumerate examples/flexible-paxos/quorums.model \
  --scenario Safe --property SingleFailureAvailable --solver owned \
  --limit 12 --after page-1/cursor.json --out-dir page-2
```

The next cursor appears as `next_cursor` in the report. When requested,
Workbench saves it as `cursor.json` after the configuration files.
Use this cursor only with the same source, scenario, property, and
solver order. Ordinary enumeration resumes from a configuration
artifact and uses its own discovery order.

Each request charges work for rebuilding the prior prefix, solving,
typed validation, and checking contradictions. The `work.prefix`
amount is included in `work.used`. Larger pages can reduce repeated
prefix work. A work cutoff returns exit code 3 and keeps any verified
configurations already returned. If the report includes a cursor, use
it with a larger work allowance. A terminal retry can finish without
returning another configuration. Fixed bounds can stop paging without
a cursor.

Generate the report's Draft 2020-12 JSON Schema and read a saved page
with the engine-free protocol crate.

```sh
mise run schemas:generate -- owned-enumeration.json owned-enumeration-v1
cargo run --locked -p model-workbench-protocol \
  --example read_owned_enumeration -- page-report.json
```


(certified-safety-reduction)=
## Certified safety reduction

Use `check MODEL --scenario S --property P --reduce-safety` in a standard
native installation. Select a declared state invariant and a scenario
with fixed constants and guarded action updates. To request symmetry, use
`--symmetry-class SORT=MEMBER,MEMBER` with distinct fieldless variants
from the same enum. You can request one class per enum. A class of
`n` members uses `n - 1` adjacent swaps, with a limit of 16 swaps across
all classes. Workbench checks each swap before using symmetry. If it
cannot certify the reduction, the command declines the request.

Ordered symmetry also checks the state representation. A direct
enum field can hold the reviewer in the [review receipt example](models/review-receipt.md).
A state variable of type `Set<Person>` prevents this strategy even when
the reviewers play identical roles. Each enum you group can have at most
32 values, even if you select just two. Omit the symmetry class to try
projection alone.

The result counts representative states and generated named edges.
Add `--json` for the `model-workbench/reduced-safety-check/v1` schema.
A resource cutoff identifies the phase that did not complete. Use
`--trace PATH` to save a concrete violation and `replay MODEL TRACE`
to check the trace against the original model. Ordinary checking uses
the labeled state space when you omit the reduction flags. See the
[authorization benchmark](https://github.com/asimihsan/model-workbench/tree/main/examples/authorization-scale#try-certified-reduction-through-the-cli)
for runnable examples.

### Select a binding strategy for ordered symmetry

For a reduced check with `--symmetry-class`, the CLI now uses
`--binding-strategy membership` by default. It takes candidates directly
from supported membership tests over the current state. Other actions
use prefix pruning or enumeration. Prefix pruning evaluates supported
guards as arguments become bound.

Use `--binding-strategy prefix` to skip indexing. To reproduce the previous
default and its work charges, use `--binding-strategy enumerate`.
Changing the strategy can change which checks finish within a work limit.
Checks without symmetry classes keep their existing behavior.

The JSON request records the effective strategy. In version 1 an absent
`binding_strategy` means enumeration, including in older reports. Once planning finishes,
`binding_execution` reports the planned actions and started binding
groups by strategy, plus candidate and prefix-rejection counts. A
membership request can have zero planned membership actions. The
binding strategy changes traversal work. The checker still certifies
the quotient and replays any concrete counterexample.

With `--all`, each row has its own certification, work allowance,
and binding counts. Batch workers return these rows in declaration
order. Ordered symmetry classes and `--share-safety` remain
incompatible.

### Bound empty-group reuse

With `--binding-strategy membership`, add
`--empty-cache-limits KEYS,ORDINALS` to reuse completed action groups that
produced no successors. For example, `--empty-cache-limits 16384,1048576`
selects the largest supported retention allowance. An ordinal represents
one value in a retained dependency key. A zero key limit disables
retention. Groups that exceed either limit continue through ordinary
indexed evaluation. These limits are per query in a batch.

Cache hits charge the same logical work as uncached evaluation. The
checker still replays a concrete counterexample against the original
model. The JSON result records the requested limits and an
`empty_cache_execution` field with planning status. When the cache is
ready, the field reports eligible actions, retained keys and ordinals,
hits, logical work charged on hits, and groups that could not be
retained. Cache hits bypass physical binding generation, so they are
reported separately from started binding groups. A CLI diagnostic has
no cache execution evidence.

### Reduce a batch of safety checks

Use `--all --reduce-safety` to request reduction for each selected query.

```sh
model-workbench check design.model --all --reduce-safety \
  --scenario Repaired --property Safe --property NoDoubleWrite \
  --jobs 4 --trace-dir traces --json
```

Each row uses its own work allowance and carries its own outcome.
Workbench replays each reduced violation before returning it. If a
selected query falls outside the supported
fragment, Workbench reports a diagnostic for that row and continues with
the rest of the batch. The `--json` report uses
`model-workbench/reduced-safety-batch/v1`. Use `--jobs N` for up to eight
independent native workers. Rows and traces follow model declaration
order and each worker uses the selected query's full work allowance.

A build with `shared-safety-study` can add `--share-safety` to a reduced
batch. Workbench shares traversal among fixed state invariants with
the same certified projection in one scenario. With multiple workers,
separate groups can run concurrently, and their rows and traces still
publish in declaration order. Use independent reduced checks for
requested symmetry classes.

### Inspect a reduction before searching

Use the same scenario, property, and optional symmetry classes you plan to
check.

```sh
model-workbench inspect-property design.model --scenario S --property Safe \
  --explain-search --symmetry-class Peer=B,C
```

The report lists the state variables required for the reduction and the
variables it can omit from its search keys. When a plan is ready, the
requested classes have passed the planning checks for that model and
scenario. A decline explains the first unsupported part of the request.

Copy the displayed check flags into `check` with the same model, scenario,
and property. The flags preserve both work allowances and every requested
symmetry class. The check still has to initialize and explore the model.
It can report a cutoff or an initialization error.

Add `--json` for `model-workbench/reduction-plan/v1`. Exit code 0 means the
plan is ready, 2 reports a decline or an error, and 3 reports a resource
cutoff. The work count covers planning. The inspection visits no states.

Use `--analysis-work-limit N` to change the dependency certification
allowance for this inspection or `check --reduce-safety`. In a batch,
each query gets its own analysis allowance, including when queries
share a traversal. The
default is 65,536 work units. These
units also count toward `--work-limit`. The JSON request records an
explicit cap. If both allowances run out together, the report attributes
the cutoff to the overall planning allowance. Carry the same cap and selection from inspection into the check.

For Rust consumers, use the protocol crate's `reduction_plan::Report::decode`,
`reduced_safety::Report::decode`, or `reduced_safety_batch::Envelope::decode`.
These readers check the shape of symmetry classes for ready plans and
definitive results. An error or planning cutoff can retain a malformed
request. For example, planning can exhaust its budget on the first class
before it encounters a duplicate member in the second. Only the engine
can check the named variants and certify their swaps against the model.

## Limits and coverage

The [completion and cutoff explanation](foundations.md#completion-cutoff-and-replay)
describes what these limits mean for a verdict.

The source limit is {{ source_limit }}. Configuration and trace artifacts are capped at 16 MiB each. The JSON wire limit is 64 MiB. The default semantic work limit is five million units. Parser, type-expansion, and materialization limits are separate bounded stages. One search can number 4,294,967,296 states and the same number of distinct variable values. Past either limit, it stops with `StateLimit` and gives no verdict.

Each free constant must fit the portable ordinal-domain limit and the
materialized value limit. For a free relation with 31 possible tuples,
there are 2³¹ values. With 32 possible tuples, there are 2³² values,
which exceeds the ordinal-domain limit. A fixed sparse relation can
have a larger tuple domain. Full Alloy/TLA+ language parity and
arbitrary temporal logic are outside current coverage.

For a structural query, `--generation projected` can skip repeated
search over free constants that its facts and query never read. When
the projection applies, the report says `coverage=projected`. Candidate
and admissible counts refer to representatives visited. Saved
instances contain every constant and can be checked with `--instance`.
Use the ordinary generator with a pin or canonical row keys. Projection
keeps the same domain limits and leaves an empty product empty.

## Owned solver results for arrangements

The opt-in Rust solver can check supported arrangement invariants as well
as find matching instances. For an invariant, the compiled target describes
a violating arrangement. The solver checks the individual assignment with
the original typed evaluator before returning `Violation`. A `Holds`
result also requires a verified arrangement that satisfies the facts.
Inconsistent facts return `NoAdmissibleConfiguration`. An exhausted search
or verification budget gives a cutoff.

When updating a Rust consumer, add `Violation { assignment }` and `Holds`
to exhaustive matches on `OwnedStructuralAnswer`. The solver probe reports
the corresponding verdict strings `violation` and `holds`. Code that calls
`StructuralFormula::verify_match` for an invariant should expect
`Outcome::Violation` for a verified witness.

## Meaning of actions

Guarded assignments update simultaneously and frame unwritten variables. Explicit relations constrain the whole next state; omitted variables remain unconstrained. Automatic execution never invents a frame rule for a partial relation. It retains enumeration whenever uniqueness or totality is uncertified.

### Read map changes in a replay

The first line of state shows the full initial map. Later steps show
changed entries in key order. For example, `cached[Left]=true` changes
one replica, leaving its peers unchanged. Nested changes include each
key, as in `cached[Left][Request]=true`. An empty map is printed as
`{}`. A removal is identified explicitly as `remove cached[Left]`.
If entry paths would make a change exceptionally long, replay prints
the complete updated field. The saved trace contains every complete
destination state.

### Shorten an exactly repeated temporal loop

```sh
model-workbench replay MODEL TRACE --shorten-loop NEW_TRACE
```

The command verifies the original trace and looks for repeated copies of
the same grounded loop. If found, it retains the prefix and one copy of
the loop. Before writing a new trace, it strictly replays the shortened
version against the same model, trigger, grounded obligation and fairness
assumptions. It leaves the input and any existing destination intact.

`status=unchanged` means no repeat was found, and the command writes no
file. `status=cutoff` names the unfinished phase. The shared work limit
covers replay and the step comparisons. Only exact repetitions are
removed, so a trace that can be shortened by a different valid schedule
may still report unchanged.

(artifacts)=
## Artifacts

Configurations and traces bind to exact source bytes. Checksums detect accidental changes; they do not certify semantic validity. Loading and replay revalidate the assignment, initial state, named actions, endpoint, and, for lassos, the response grounding, loop, and fairness obligations.

Keep the JSON trace when you export a Mermaid diagram. The drawing
shows one execution. Only the trace can be replayed.

The JSON and WASM operation `replay_diagram` takes the same `source`,
`trace` and optional decimal `work_limit` strings as `replay`. It runs strict
replay before drawing any steps. A successful `replay_diagram_v1` report
includes the source and trace SHA-256 digests, selection, step count,
lasso details when present, replay work and Mermaid source. The drawing
labels the execution as replayed. It makes no claim about other executions.

The browser checks the response digest again before showing a diagram,
offering a download or returning it through WebMCP. A changed response
makes the diagram unavailable. Keep the original trace and replay it to
verify the execution. A digest alone cannot establish who produced it.

The optional `detail` string selects the presentation. The default,
`"explained"`, shows each action and what changed. Set `"full"` to
include scenario bindings and the entire initial state as well.
Both views use the same replay work allowance. The **instance bindings**
note lists assignments beyond the scenario. The trace does not say
whether the engineer supplied them or the checker found them.

A drawing over 128 steps or 48 KiB returns a cutoff without a partial
diagram. Use ordinary replay to inspect the steps or the native
`replay --mermaid PATH` command to export a larger diagram.

(recording-checks)=
## Check an external recording

```sh
model-workbench check-recording model.model --scenario Safe \
  --mapping mapping.json --recording execution.json --json
```

An application adapter records caller inputs, replies, and observations.
Each step's observations describe the state after its command. The
mapping lists permitted model calls for each input and says which
observations the recording must contain. A reply can be a fixed label or
a label selected by a typed field of the candidate destination state.
Use `@stutter` to explicitly permit an unchanged state without a named
action. Command selectors and action arguments use the model's canonical
typed values. Atom selectors use identities in the selected scope.

| Document | Schema | Contents |
| --- | --- | --- |
| Mapping | `model-workbench/observation-mapping/v1` | Field requirements, caller commands, action alternatives and expected replies |
| Recording | `model-workbench/recording/v1` | Exact model identity, initial observation, ordered commands and completion status |
| Report | `model-workbench/recording-check/v1` | Bound input identities, verification work and result |

Each recorded step contains `command`, typed `arguments`, `reply` and
`destination`. The destination holds the observations from after that
command. Record `completion` as `interrupted` if capture ends early.
Step 0 denotes the initial observation, and commands start at step 1.

The recording binds the exact model source, scenario, declared behavioral
invariant, typed configuration, implementation revision, and the mapping's
revision and SHA-256 digest. Reformatting the mapping changes its digest.
An omitted optional observation field places no constraint on the
modeled state. An absent required field or reply leaves the comparison
unresolved. A mapping can list several valid replies for the same
grounded action. Any of those replies can explain the recording when
the other observed fields also match.

| Exit code | Result |
| --- | --- |
| 0 | A permitted execution explains the complete recording. |
| 1 | Every compatible history was eliminated at the reported step. |
| 2 | The model selection, mapping, recording, or input file is invalid. |
| 3 | The observation was incomplete or a verification limit was reached. |

The JSON report states the work spent and, on disagreement, gives up to
eight examples of the expected observations. A matched report includes
one verified model path. Its observations cover this execution.

Use `mise run schemas:generate` with a new output path and one of
`recording`, `recording-mapping`, or `recording-report` to write the
Draft 2020-12 schema for each format.

A Rust application can read a saved report with
`model_workbench_protocol::recording::decode_recording_check` using only
the protocol crate. Try the reader example from the repository root.

```sh
cargo run --locked -p model-workbench-protocol --example read_recording_report -- report.json
```

The reader bounds its input and displays the saved outcome. To verify
the result against the model and the actual observations, run
`check-recording` with the original model, mapping and recording.

If a matched report ends with a pending request, use the
WebMCP tools in the browser to examine the
model path. Give `model_workbench_recording_response` the exact report
text and original source. Choose a response property and supply its
typed bindings as compact JSON text. For a request named `First`
bound to `r`, the text could be

```json
[{"name":"r","value":{"kind":"atom","value":{"sort":"Request","name":"First"}}}]
```

A null `responded_at` means the response was still due at the last
observed state. A cutoff can leave later states unexamined. To explore
fair futures from the end of the path, pass the same inputs and the
obligation’s `triggered_at` index as `trigger` to
`model_workbench_recording_continuation`. Replay any returned failure
trace against the original source. It describes one possible modeled
future beyond the recording.

(operation-mappings)=
### Match a command that spans several model actions

Use `--operation-mapping operations.json` in place of `--mapping`
when one external command can execute several modeled actions. The
recording format stays the same. Record the caller's command, reply,
and final observations. The mapping supplies the permitted internal
actions.

An operation mapping uses `model-workbench/operation-mapping/v1`.
Its `observations` field contains an ordinary observation mapping. For
a command listed in `operations`, the original alternatives select
the entry action. Each operation supplies `command`, an `internal`
list of named action and argument mappings, `internal_steps`, and
typed model bindings in `complete_when`. Commands outside the list
still use one modeled step.

For example, a request processor can apply an effect and then record
a deduplication marker within one delivery command. The entry applies
the effect, the internal allowlist permits writing the marker, and
the completion bindings require the pending write to be idle. Reply
rules apply to the completed state. An intermediate state can match
the recorded effect count while the marker remains unwritten.

Workbench retains compatible paths up to the verification limits.
Each operation allows up to 64 internal steps. Across the entire
capture, Workbench also limits a compatible path to 256 modeled steps,
including entries and internal steps. A capture may reach this
ceiling before it reaches the 256-command input limit. For example,
128 commands with two modeled steps each fit exactly. A further
command remains unresolved even with work units available.

The report uses
`model-workbench/operation-recording-check/v1`. A successful result's
`command_ends` lists cumulative modeled step counts after each
external command. These boundaries identify the intervening modeled
actions without requiring the implementation recorder to observe them.

Add `--explain-path` to an operation-mapping check for a text listing
of the recorded calls, inputs and replies alongside their grounded
model actions. Command
and model step numbers both start at one. The listing shows one
verified explanation of a complete capture. Mismatches and
unresolved captures keep their ordinary diagnostics. Use `--json`
when a program needs the complete path and destination states.

An entry can use `@stutter` to observe an unchanged model state.
Internal steps must be named model actions.
An interrupted capture with a fully matched prefix reports the next
external command as unresolved. If a pending operation reaches its
bound first, the report identifies that operation's external command.

Response observations and fair continuation replay the complete matched
model path. Their trigger and response positions count model states,
starting at zero for the initial state. They can refer to an internal
state that the recorder never sampled.

Use the `operation-mapping-v1` and `operation-recording-check-v1`
arguments to `mise run schemas:generate` to export these contracts.

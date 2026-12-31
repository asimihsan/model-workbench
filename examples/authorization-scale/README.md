# How large an authorization model can we check?

A workspace owner grants members access to channels. A revoked invitation
should stay revoked, and removing a member should end their access. A
policy that denies every grant satisfies the safety checks and fails the
legal-grant reachability check.

Generate a scope, then screen it with the Workbench browser engine.

```sh
python3 examples/authorization-scale/generate.py small > /tmp/authorization-small.model
node examples/authorization-scale/screen.cjs "$BUNDLE_DIR/engine.js" /tmp/authorization-small.model 5000000
```

Each scenario fixes its configuration. The two-entry invitation and
grant stores retain insertion order. Use a case such as `users-3` to grow
one dimension from Tiny. The independent workspace sweep keeps two
channels. In scopes with more than two workspaces, a workspace can host
invitations without having a home channel. A cutoff leaves the expected
verdict unverified.

To grow from Small, choose `small-plus-users`, `small-plus-channels`,
or `small-plus-roles`. For another workspace, run both
`small-plus-workspaces-fixed-homes` and `small-plus-workspaces-spread-homes`.
The first preserves Small's channel assignments and leaves the new
workspace without a home channel. The second spreads the same channels
across all three workspaces. Both configurations retain the two-entry
stores.

## Compare with TLC and Apalache

Run the independent TLA+ model with the same TLC jar pinned by the
Two-Phase Commit example. The Linux harness compares all Tiny verdicts,
checks shortest witness lengths, and records one-process CPU and peak
RSS alongside wall time. Use the same named scope in both tools.
Regenerate old TLC configurations to supply the channel placement
constant before running the updated TLA+ model.

```sh
python3 examples/authorization-scale/check_tlc.py \
  --java "$JAVA_HOME/bin/java" --jar "$TLC_JAR" --output target/authorization-tlc
```

Use `--scope small --safety-only` to check the repaired model at the next
combined scope. The harness limits Java heap size and elapsed time.
Each completed run reports the total generated states and distinct
states. The generated count includes the initial state.

For `Repaired`, the comparison also checks an independent count of the
complete graph. The oracle counts ordered invitation patterns and the
grants and endorsements they can admit. It predicts 379,771 states and
909,696 named transitions for Medium. The larger counts are predictions
until a checker exhausts those scopes.

The count can reject a wrong reported graph size. Matching totals alone
cannot establish exhaustion. Inspect the outcome to see whether the
checker finished or reached a limit.

The same module type-checks in Apalache. Use the TLC-generated
`JointPromotion-NoUnexpectedAdmin/WorkspaceAccess.cfg` configuration
and run Apalache from the checkout with this command.

```sh
mise exec -- apalache-mc check \
  --config=target/authorization-tlc/JointPromotion-NoUnexpectedAdmin/WorkspaceAccess.cfg \
  --length=5 examples/authorization-scale/tla/WorkspaceAccess.tla
```

The two approvals first permit an administrator grant at depth five.
Depth four checks only the executions up to that bound.

Run the same bounded comparisons at larger scopes with pinned Apalache.

```sh
mise run bench:authorization-apalache -- target/authorization-apalache \
  --scope small --scope medium --scope large --seconds 10 --rss-mib 768
```

Each scope checks the repaired policy at depths two through five. It compares
the cross-workspace violation at depths two and three and joint promotion
at depths four and five. The harness verifies every expected violation's
trace against its scope, membership and grant changes. A result without a
counterexample covers only the stated action bound.

For the shorter qualification run, use `--scope tiny --seconds 45
--require-complete`. It rejects resource cutoffs and retains the
completed and cutoff counts with hashes for the tool, model and harness.
Set `--expected-revision SHA` to require the matching committed inputs.
The Tiny scope uses one workspace, so it cannot exercise the
cross-workspace failure. Use Small or larger for that check.

## Measure native completion

Use a revision-stamped release build of the Workbench CLI on the same Linux
runner as TLC. Choose scopes near the cutoff and alternate the order of the
two tools over fresh processes.

```sh
WORKBENCH_TLC_JAR="$TLC_JAR" mise run bench:authorization-scale -- \
  "$(git rev-parse HEAD)" target/authorization-performance \
  --scope tiny --scope small --scope medium --repeat 30 \
  --seconds 10 --rss-mib 768 --work 500000000
```

Set `WORKBENCH_AUTHORIZATION_BENCHMARK_CLI` to use a prebuilt CLI.
On utility-host, supply the revision-stamped executable from a managed build.

An untimed Tiny check verifies the Workbench revision and source before
measurement. Both tools run on the same logical CPU. Each trial saves elapsed
time, user and system CPU time, and peak resident memory evidence. The Linux
wait result can include the Python supervisor's pre-exec footprint. The
sampled child peak and supervisor footprint appear separately. The harness
stops a child when a sample crosses the RSS ceiling. A peak reported only by
the wait result leaves the outcome unresolved at that memory ceiling.

Workbench also has a deterministic work limit. TLC uses a separate Java heap
limit within the shared RSS ceiling. The output distinguishes both limits
from the common elapsed-time cutoff. On exhaustion, the harness checks that
both tools count the same reachable states and transitions.

To compare completed Medium runs, give both tools a longer deadline and
raise the Workbench work limit. Use this separate run to measure full
exploration.

```sh
WORKBENCH_TLC_JAR="$TLC_JAR" mise run bench:authorization-scale -- \
  "$(git rev-parse HEAD)" target/authorization-medium-completion \
  --scope medium --repeat 2 --work 7000000000 --seconds 180 \
  --rss-mib 768 --heap-mib 512 --require-exhaustion
```

The completion option saves every trial and fails if either tool reaches
a resource limit. Completed runs must match the independent graph
counts. The scope ladder above measures progress under smaller budgets.

## Measure independent checks on a shared document

Run the safety batch baseline to measure the cost of checking one, two
or three properties against the same prepared model.

```sh
mise run bench:safety-batch-baseline -- \
  "$(git rev-parse HEAD)" target/authorization-batch-tiny
```

Use `--scope small` for the larger graph. Each property receives its own
work allowance. The trials rotate the selected properties and batch sizes.
The `AuthorizationSafe` conjunction visits the same graph once and serves
as a comparison for these repaired cases. The campaign checks each
completed result against independent state and edge counts.

Use the timing arm for fresh-process CPU, wall time and peak memory. The
phase arm records preparation, per-query elaboration and search with
instrumentation. Successor phases include predicate callbacks and
deduplication. Inclusive times overlap with their child phases. Retain
cutoffs separately when comparing completed trials.

On utility-host, set `WORKBENCH_BATCH_LAB` and `WORKBENCH_BATCH_PHASE_LAB`
to the matching revision's release lab binaries. Build the second with
`phase-events`.

Pass `--compare-shared` to compare the experimental fixed-model
safety arms. Both lower the same declared queries and use the same
Core work allowance for each check. The shared arm runs one search
and reports physical traversal work alongside the individual logical
counters. Fixed-model results exclude configuration generation, so
compare their work totals within this experiment. For prebuilt labs,
enable `shared-safety-study` in both binaries.

## Compare full and reduced safety checks

The experimental native lab compares a fixed-scenario invariant under
ordinary checking and projected admission. Each fresh process uses the
same revision, CPU, model, and limits. The comparison checks labeled
counts against the independent graph oracle and representative counts
against the projection controls.

```sh
mise run bench:behavioral-projection -- "$(git rev-parse HEAD)" evidence/projection-tiny \
  --scope tiny --repeat 3 --require-completion
```

Use a new evidence directory. On utility-host, set
`WORKBENCH_PROJECTION_LAB` to a revision-stamped release binary built
with `behavioral-reduction-study`. Other environments can build the
lab through the task. Timing uses an uninstrumented system-allocator
binary for both modes.

Pass `--candidate prefix` to compare full traversal with ordered binding
pruning. That study retains labeled state and edge counts and reports
visited binding candidates, prefix rejections, and analysis work.

```sh
mise run bench:behavioral-projection -- "$(git rev-parse HEAD)" evidence/prefix-tiny \
  --candidate prefix --scope tiny --repeat 3 --require-completion
```

Choose `--scope medium` to try the 10-second, 500-million-work-unit
target. Override `--seconds`, `--work`, and `--rss-mib` to measure
completion at separate limits. Use `--joint --scope small` for the
five-action negative control. Each mode must replay its violation
within the same total work allowance. The ordinary mode serializes
and reads its saved trace, and the projected mode validates the
concrete witness directly. Keep those verification costs visible
when comparing negative-query timings.

The campaign retains raw process receipts, cutoffs, and completed
timing distributions. A wall or RSS cutoff stays separate from native
work and retention cutoffs. Report the largest completed scope at a
fixed budget alongside CPU time and peak RSS.

### Inspect combined symmetry classes

Use the lab to compare different proposed classes on the Repaired
check. Each variant outside a named class keeps its identity.

```sh
mise exec -- python examples/authorization-scale/generate.py medium > authorization-medium.model
"$LAB" projection projected-classes authorization-medium.model Repaired AuthorizationSafe \
  500000000 User:U2,U3 Role:Role2,Role3
```

The lab checks each adjacent transposition in the typed model before
merging states. It rejects a class if the lifted transposition changes
a retained sort outside that class. JointPromotion keeps its two
endorsements, so its lifted User swap cannot use this key. With a
Role-only class the lab can still find and strictly replay the
JointPromotion failure.

The independent Medium graph has 9,389 representatives under the two
classes above, compared with 30,187 under projection alone. Including
Viewer in the Role class gives 4,145 representatives. These figures
describe the graph. Measure a native run to determine whether it
completes within a given budget. To collect matched measurements
against projection alone, run the campaign with the same binary and
work, wall time and peak memory limits for both arms.

```sh
mise run bench:behavioral-projection -- "$(git rev-parse HEAD)" evidence/ordered-classes \
  --ordered-classes
```

The campaign requires the Small/Repaired and Small/JointPromotion
controls to complete in both arms. The full `--ordered-classes`
campaign uses one release lab with both `behavioral-reduction-study`
and `shared-safety-study` enabled. It records the resources and phase
of any Medium or Large cutoff. The Large trial allows 60 seconds and
two billion work units per process, with the same 768 MiB memory cap.

### Save a concrete counterexample from a reduced search

The experimental Lab can export a standard Workbench trace after it
strictly replays a violation. Generate the Small model, then ask whether
the joint approval policy can grant unexpected administration.

```sh
mise exec -- python examples/authorization-scale/generate.py small > authorization-small.model
"$LAB" projection-trace authorization-small.model JointPromotion NoUnexpectedAdmin \
  50000000 Role:Viewer,Role2 > joint-promotion.trace.json
model-workbench replay authorization-small.model joint-promotion.trace.json
```

The replay should show `issue`, `accept`, `delegate`, `review`, and
`promote` in order. The trace contains the concrete states and grounded
arguments. Edit the model and replay rejects the source mismatch.
Omit the enum class to use dependency projection alone. If the check
holds, reaches a limit, or declines the reduction, the command exits
with a diagnostic before writing trace bytes.

### Compare binding indexes across channel placements

The same three users, three workspaces, three channels, and three roles
can yield different graphs depending on where the channels live.
Compare the prefix visitor and the membership index while keeping the
policy and symmetry classes fixed.

```sh
mise run bench:behavioral-projection -- "$(git rev-parse HEAD)" evidence/fixed-channel-homes \
  --scope small-plus-workspaces-fixed-homes \
  --reference projected-classes-prefix --candidate projected-classes-membership \
  --repeat 3 --require-completion
```

Run again with `--scope small-plus-workspaces-spread-homes` and a new
evidence directory. The fixed placement leaves the added workspace
without a channel. The spread placement moves one channel there.

Both engines must exhaust the same representative graph for each
placement. The independent oracle expects 2,509 representatives and
10,014 named edges with fixed homes, and 1,909 representatives and
6,390 named edges with spread homes. It also checks how many invitation
bindings the index avoids. Use repeated wall time, CPU time, and both
memory observations to judge the cost of building and using the index.

The `--held-out-membership` profile runs thirty interleaved pairs on
each placement for indexing and then for incremental empty-group cache
reuse. It reuses the same completed-graph and binding-count controls.

```sh
mise run bench:behavioral-projection -- \
  "$(git rev-parse HEAD)" evidence/held-out-membership --held-out-membership
```

The cache comparison keeps membership indexing enabled in both arms.
Keep that comparison separate from the prefix-to-index comparison.

On revision `bf6f186`, all thirty pairs completed for each placement
and comparison on one CPU. Each run used a ten-second deadline,
500 million work units and a 768 MiB memory ceiling.

| Placement | Prefix | Membership | Membership without cache | Membership with cache |
| --- | ---: | ---: | ---: | ---: |
| Fixed homes | 219 ms | 183 ms | 185 ms | 171 ms |
| Spread homes | 170 ms | 143 ms | 141 ms | 133 ms |

These are median elapsed times from two separately interleaved
comparisons per placement. The cache preserved logical work. It saved
about 8–14 ms in these small placements. The peak-memory measurements
are too close here to select a cache allowance.

### What finished at fixed budgets

Native validation run 1032 at revision `f75f18b` compared the two
arms with one release Lab on one CPU. These are results for the
Repaired policy and the `AuthorizationSafe` invariant. Both scopes use
the role class `Viewer,Role2,Role3`. Medium uses the user class `U2,U3`
and Large uses `U2,U3,U4,U5`.

| Scope | Work limit | Projection alone | Projected classes | Completed median wall time | Class representatives | Class generated edges |
| --- | ---: | --- | --- | ---: | ---: | ---: |
| Medium | 500,000,000 | 3 work cutoffs | 3 holds | 1.148 s | 4,145 | 18,695 |
| Large | 2,000,000,000 | 2 work cutoffs | 2 holds | 5.824 s | 9,265 | 45,312 |

Use these trials to assess completion at the stated limits. A cutoff
provides no time to completion for the projection-only arm. Both Small
JointPromotion arms found and strictly replayed the same five actions.
That control tests whether the reduction preserves a failure involving
both endorsements.

To investigate Stress separately, run a bounded comparison.

```sh
mise run bench:behavioral-projection -- "$(git rev-parse HEAD)" evidence/ordered-classes-stress \
  --reference projected --candidate projected-classes --scope stress --repeat 1
```

Stress allows seven billion work units and five minutes per process.
The independent oracle counted 17,729 representatives and 95,414
generated edges. The comparison reports cutoffs if either arm cannot
complete within the budget.

## Try certified reduction through the CLI

The standard native CLI accepts explicit reduced safety checks. Select
one declared state invariant and a scenario with fixed constants.

```sh
cargo build --release --locked -p model-workbench-cli
python3 examples/authorization-scale/generate.py medium > /tmp/authorization-medium.model
target/release/model-workbench check /tmp/authorization-medium.model \
  --scenario Repaired --property AuthorizationSafe --reduce-safety \
  --symmetry-class User=U2,U3 --symmetry-class Role=Viewer,Role2,Role3 \
  --work-limit 500000000
```

The certificate uses the selected property's dependencies and checks each
requested symmetry class. The report gives representative counts and
generated named edges. A cutoff identifies the phase or internal limit
that prevented a definitive result. Use the ordinary check command
without reduction flags to inspect the labeled search with its own
resource allowance.

The Medium check uses membership indexing by default. Add `--json`
and inspect `binding_execution.started_groups`
to see which generators ran. Use `--binding-strategy prefix` to compare
the result with prefix pruning under the same certified classes.
The matched Lab comparison pins `--binding-strategy enumerate` to
preserve the original traversal and work accounting.

To investigate a failure, generate the Small model and ask Workbench to
save a concrete trace.

```sh
python3 examples/authorization-scale/generate.py small > /tmp/authorization-small.model
target/release/model-workbench check /tmp/authorization-small.model \
  --scenario JointPromotion --property NoUnexpectedAdmin --reduce-safety \
  --symmetry-class Role=Viewer,Role2 --work-limit 50000000 \
  --trace /tmp/authorization-joint.trace.json
target/release/model-workbench replay /tmp/authorization-small.model \
  /tmp/authorization-joint.trace.json
```

The trace uses the ordinary replay format and is bound to the model
source and scenario. Add `--json` to a reduced check to emit
`model-workbench/reduced-safety-check/v1`. Its result reports work as
decimal strings and records the cutoff reason when the search is
inconclusive. Trace publication has its own status and digest. For
example, a trace path collision keeps the verification result and
causes exit status 2.

For a reduced batch, add `--all` and select
the invariants you want to check with repeated `--scenario` and
`--property` filters. With explicit symmetry classes, you can also
select `--binding-strategy membership` and inspect each row's binding
counts. Use ordinary checking for other query kinds and its pinned JSON
versions.

Generate the reduced-check reference schema with Mise.

```sh
mise run schemas:generate -- reduced-safety-check.json reduced-safety-check-v1
```

### Check whether projection helps your model

Use `inspect-property --explain-search` with the same scenario and property
to see which state fields remain in the reduction key. Then compare the
ordinary and reduced checks under the same work allowance. Omitting a
field can shrink the key while leaving the number of reachable states
unchanged if the retained fields already distinguish those states.

The following fixed-allowance native control used revision
`b7d6ea1` with a five-million-unit work limit.

| Completed safety check | Labeled states | Projected representatives | Ordinary work | Reduced work |
| --- | ---: | ---: | ---: | ---: |
| [Durable Inbox](../durable-inbox/README.md), Safe and AtMostOnce | 60 | 27 | 23,509 | 12,676 |
| [Fencing acknowledgments](../fencing/README.md), Durable and NoStaleWrites | 224 | 160 | 93,312 | 76,752 |
| [Transactional Outbox](../transactional-outbox/README.md), Deduplicated and AtMostOnce | 23 | 23 | 2,710 | 3,886 |

The Outbox plan omits `duplicateReceived`, but it still visits 23
representatives. For Durable Inbox, omitting the effects, acknowledgment
and post-recovery duplicate fields merges more than half of the
labeled states. The work totals include the charged analysis and
traversal. These are logical work measurements from the stated
revision and scope. Wall-clock gains require a separate timing run.

## Measure the reduced CLI against the Lab

Use a revision-stamped release Lab built with `behavioral-reduction-study`
and a system allocator, as in the projection campaigns. The following
run compares ordinary and reduced checks from the same release CLI
against the projected-class Lab.

```sh
mise run bench:authorization-scale -- "$(git rev-parse HEAD)" evidence/medium-reduced-cli \
  --scope medium --repeat 30 --projection-lab "$LAB" --reduced-check \
  --require-projected-completion
```

The benchmark uses all six arm orders. It checks the model hash, versioned
CLI report, independent graph counts and identical reduced work between
the CLI and Lab. The completion flag permits ordinary work or process
cutoffs and requires the two reduced arms to finish. Review comparable
completed trials and keep cutoff counts visible when interpreting the
timings.

The Lab also accepts an explicit key and value-ordinal allowance for
the empty-group cache. For example, the following command limits a
Medium run to 1,024 retained keys and 4,096 retained ordinals.

```sh
"$LAB" projection projected-classes-empty-cache /tmp/authorization-medium.model \
  Repaired AuthorizationSafe 500000000 User:U2,U3 Role:Viewer,Role2,Role3 \
  --empty-cache-limits=1024,4096
```

Compare with the same Lab's `projected-classes` run. The caps bound
retained entries and value indexes. Record process RSS separately when
estimating memory costs. The JSON records the explicit caps, observed
retention, and the original deterministic search work.

## Compare projection with ordinary checking and TLC

Give the TLC harness a revision-stamped, system-allocator release Lab
built with `behavioral-reduction-study`. It runs the ordinary CLI, the
projected-class Lab and pinned TLC on the same CPU. Use six trials to
run each possible order of the three arms.

```sh
WORKBENCH_TLC_JAR="$TLC_JAR" mise run bench:authorization-scale -- "$(git rev-parse HEAD)" evidence/medium-three-arms \
  --scope medium --repeat 6 --projection-lab "$LAB"
```

The Workbench arms share a deterministic work limit. All arms share
a wall limit and resident-memory ceiling. TLC uses its own Java heap
limit. The harness checks labeled and representative graph counts
against their respective independent expectations. Compare completion
under the common limits first. Compare elapsed times for completed
checks and retain every cutoff separately. The ordinary CLI and Lab
are different executables. Use the same-Lab comparisons above to
isolate the effect of projection.

### Hold the domains fixed and vary channel placement

Run both held-out placements to compare all three engines at the
same authorization scope and under the same limits.

```sh
WORKBENCH_TLC_JAR="$TLC_JAR" mise run bench:authorization-scale -- \
  "$(git rev-parse HEAD)" evidence/channel-placement-three-arms \
  --scope small-plus-workspaces-fixed-homes --scope small-plus-workspaces-spread-homes \
  --repeat 6 --seconds 20 --work 1200000000 --rss-mib 768 --heap-mib 384 \
  --projection-lab "$LAB"
```

With fixed homes the ordinary engines should exhaust 51,565 states.
With spread homes they should exhaust 22,453 states. The Lab should
retain 2,509 and 1,909 representatives respectively. Compare CPU time,
wall time and observed resident memory only for completed matched
trials. Use the separate prefix and membership comparison to isolate
indexing costs.

In the single-CPU pilot at `15e8868`, every engine established the
invariant in all six trials per placement. These are median elapsed
seconds across the six execution orders under the limits above.

| Channel placement | Ordinary CLI | TLC | Lab with projection and symmetry |
| --- | ---: | ---: | ---: |
| Fixed homes | 7.091 | 5.727 | 0.357 |
| Spread homes | 3.103 | 3.340 | 0.274 |

Moving one channel changed the graph enough to reverse the timing order
of TLC and the ordinary CLI. Keep the placement in any benchmark report.
The reduced Lab finished fastest in both cases. These measurements cover
two placements of one model and include the cost of starting each process.

## Compare shared and isolated projection

Build the lab with the `behavioral-reduction-study` and
`shared-safety-study` features. The authorization batch fixture
declares the three Repaired properties so the lab can select them.

```sh
PYTHONPATH=examples/authorization-scale mise exec -- python -B -c \
  'from compare_safety_batch import source_for_scope; print(source_for_scope("small"), end="")' \
  > authorization-batch.model
"$LAB" batch-fixed projected-isolated authorization-batch.model Repaired \
  500000000 NoUnexpectedAdmin NoRevokedAcceptance AccessIsLocal
"$LAB" batch-fixed projected-shared authorization-batch.model Repaired \
  500000000 NoUnexpectedAdmin NoRevokedAcceptance AccessIsLocal
```

Both modes apply the same projection and work allowance to each
property. The shared report lists each group of checks whose
certified projections coincide, and the physical work and named
edges for that traversal. Each property retains its own logical work
and any concrete witness must pass strict replay. A shared group can
continue after one of its queries reaches a verdict or cutoff.

The ordered-classes qualification also runs three paired Small
batches using this same input. It checks that every logical result
matches and that the shared arm generates the 12,772-edge projected
graph once. Timing evidence is retained separately from each query's
deterministic charges.

## Measure repeated inputs to action groups

Build the lab with the `behavioral-reduction-study` feature. Give its
`transition-reuse` command an already generated authorization model.

```sh
"$LAB" transition-reuse authorization.model Repaired AuthorizationSafe 500000000
```

The census observes the complete grounded calls of each deterministic
action at every expanded state. It counts repeated source projections,
including empty groups. A cutoff leaves the interrupted action group
out of those counts. Relation steps are reported separately. The check
uses ordinary search and the same deterministic work limit. Repeated
generation work includes work for rebuilding the target, so report it
as observed cost when deciding whether to try caching.

To measure the inputs still repeated after projection and symmetry,
pass the same classes as the corresponding projected check.

```sh
"$LAB" transition-reuse authorization-medium.model Repaired AuthorizationSafe \
  500000000 User:U2,U3 Role:Viewer,Role2,Role3
```

The Large qualification campaign adds one census after the matched
timings at both Medium and Large. The observer keys on concrete
values read by each action in the
retained state. The report includes the same search work and replay
work as the projected check. Counts can be unavailable if planning
stops or the separate analysis cap is reached. Untracked groups make
the observed reuse a lower bound. Keep these instrumented runs
separate from timing trials.

## Can a replacement revive a revoked invitation?

The [invitation reissue model](invitation_reissue.model) isolates one
account with two invitation identities. After revoking the first
invitation, the owner issues a replacement. A client can then present
the earlier invitation.

Run the model's safety and reachability checks against all four policies.

```sh
model=examples/authorization-scale/invitation_reissue.model
model-workbench check "$model" --all
evidence=$(mktemp -d)
model-workbench check "$model" --scenario AccountMatch \
  --property OnlyPresentedPending --trace "$evidence/revoked-invitation.json"
model-workbench replay "$model" "$evidence/revoked-invitation.json"
```

`AccountMatch` checks for any pending invitation on the account. The
counterexample issues, revokes and replaces the first invitation,
then approves that first invitation. The account-wide check
`SomeInvitationWasPending` still holds because the replacement was
pending at the moment of approval. The `NoPendingCheck` policy shows
that this weaker check can detect approval when neither invitation
is pending.

`Exact` requires the presented invitation to be pending. It holds
and the checker finds a path that accepts the replacement.
`AccountBlock` also prevents revoked approvals, but makes accepting
the replacement unreachable. The replacement check establishes
availability for this one reissue under the declared scope.

## Measure an empty-action-group cache

This experiment reuses a completed deterministic action group only when
every guard rejected its binding. Both arms use the same certified
projected classes, executable, and work allowance. A cached group pays
the original logical charge. If that full charge does not fit, the
checker evaluates the group to preserve the exact cutoff.

```sh
mise run bench:behavioral-projection -- "$(git rev-parse HEAD)" evidence/empty-group-cache \
  --empty-group-cache
```

The harness compares Small, Medium, and Large and strictly replays the
five-action JointPromotion failure. Two more controls use projection
without atom symmetry. Durable Inbox checks the atomic policy and
must record hits. The [unique-guard fixture](unique_guard_benchmark.model)
queues 12 distinct slots in any order. Each guard input is distinct,
so it completes with one retained empty group and zero hits. Use
paired elapsed time, CPU time, and peak RSS to evaluate the cache
on each workload.

The qualification task also runs one separate Stress pair with
projection alone and projected classes. That pair uses the
seven-billion-work, five-minute and 768 MiB per-process limits.
Projection alone cannot retain the full Stress graph within its
internal retained-node ceiling. The run records which limit stops
it and whether projected classes complete. Repeat any completed
arms before comparing wall time.

### Compare shared checks through the CLI

Run the same native executable with `--share-safety` on and off.

```sh
mise run bench:shared-safety-cli -- "$(git rev-parse HEAD)" target/shared-safety-cli
```

Use a new evidence directory. The task builds a revision-stamped release
CLI with the shared-safety study feature. To reuse a matching build, set
`WORKBENCH_SHARED_SAFETY_CLI` to its executable.

The campaign runs one, two and three selected checks on Small, three on
Tiny, and three on Durable Inbox. It alternates fresh processes on one
CPU and requires each pair to emit identical reports, including logical
work. An independent graph count checks that all selected properties
exhaust the expected graph. The single-query case measures the fallback
path. Process limits and disagreements fail the campaign and retain the
observed trial.

The native campaign at
[`15e8868`](https://github.com/asimihsan/model-workbench/commit/15e88688a085df37f74e2dcbc363a7b011333615)
completed all 21 pairs. These are median wall times on one CPU.

| Workload | Pairs | Isolated checks | Requested sharing |
| --- | ---: | ---: | ---: |
| Tiny, three checks | 6 | 22.19 ms | 16.00 ms |
| Small, one check | 3 | 4.15 s | 4.14 s |
| Small, two checks | 3 | 8.29 s | 4.36 s |
| Small, three checks | 3 | 12.95 s | 5.07 s |
| Durable Inbox, three checks | 6 | 7.60 ms | 6.62 ms |

Both arms emitted byte-identical reports for each workload. On Small,
every property retained the same logical work allowance and exhausted
the same 40,325 states and 96,426 named edges. Requesting sharing
reduced median CPU time for the three-check batch from 12.89 s to 5.04 s. The
single-query result measures the cost of requesting sharing when there
is one check to run. These measurements cover the declared workloads
and the experimental native build.

Read elapsed time and CPU time separately. The sampled child RSS reports
only trials with a sample. The Linux process maximum is an upper bound
that may include memory inherited during launch. The CLI can fall back
to isolated checks, so this campaign measures the effect of requesting
shared checks. The fixed-safety Lab campaign measures physical work
directly.

## Compare native batch workers

Run the pilot on a Linux machine with four distinct CPU cores available
to the job.

```sh
mise run bench:parallel-cli -- "$(git rev-parse HEAD)" native-worker-evidence
```

The campaign interleaves one, two, and four independent workers with
shared sequential checking. Both workloads use Small authorization.
One selects four guarantees in the same scenario. The other adds
checks in three different scenarios. All arms must produce identical
reports. The evidence records elapsed and CPU time, peak process RSS,
and the time when the supervisor first saw a complete JSON row.

To see when sharing helps parallel checks, run the same queries with
one and four workers, each with sharing off and on.

```sh
mise run bench:parallel-cli -- "$(git rev-parse HEAD)" shared-worker-evidence --combined
```

The four-core pilot at `fc7be15` measured these median elapsed times
in seconds across four trials per setting.

| Small workload | One worker | One sharing | Four workers | Four sharing |
| --- | ---: | ---: | ---: | ---: |
| One scenario | 20.961 | 7.116 | 5.847 | 7.116 |
| Mixed scenarios | 30.787 | 21.554 | 11.273 | 11.717 |
| Two groups | 41.846 | 14.215 | 11.675 | 7.104 |

With one group, sharing gives a single worker all the checks. Four
independent workers finished sooner but used 20.90 CPU seconds against
7.12 with sharing. With two groups, workers could explore both graphs
at once and share work within each group. This halved elapsed time
compared with sequential sharing, with similar CPU use. Measure your
own query order and scenarios before choosing a worker count.

Use `--reduced` to compare certified projection with one or four
independent workers and one or four workers assigned to sharing groups.

```sh
mise run bench:parallel-cli -- "$(git rev-parse HEAD)" reduced-worker-evidence --reduced
```

Both comparisons include two adjacent groups in different scenarios.
The single-scenario workload exercises the serial shortcut. Compare
parallel elapsed time against the faster sequential mode for each
workload. The campaign verifies that all modes charge the same work and
exhaust the expected representative graphs. Treat first-row times as
estimates at the supervisor's 10 ms sampling resolution.

## Measure aggregate cache memory with native workers

Run four copies of the Large authorization check as one ordered batch.
Compare one and four workers with and without indexed empty-group
caching. The equivalent scenarios keep graph size fixed so the
comparison isolates worker-local retention.

```sh
mise run bench:parallel-cli -- "$(git rev-parse HEAD)" indexed-cache-workers --indexed-cache
```

An ordinary native CLI built for this checkout can be supplied through
`WORKBENCH_PARALLEL_CLI`. The driver checks its revision stamp. The
four arms use the same four distinct CPU cores and run four times in
balanced order. Every query must complete the expected representative
graph and preserve the ordered verdict and logical work across arms.

The report measures the whole CLI process, including all worker
threads. It records sampled RSS and the peak returned by `wait4`.
The cache's per-query key and ordinal limits bound retention. The
768 MiB sampled RSS cutoff bounds this experiment.

## Measure bounded transition-cache growth

Compare the same certified traversal with and without empty-group caching:

```sh
mise run bench:behavioral-projection -- \
  "$(git rev-parse HEAD)" target/authorization-cache-growth --cache-growth
```

The campaign pairs the uncached traversal with five explicit limits on
Medium, Large, and a held-out spread of channel owners. It compares
2,048 keys with either 256 or 8,192 value ordinals to isolate ordinal
retention from the key limit. The zero-retention arm still builds the
cache plan, so it keeps the separate uncached comparison.

Each pair uses the same native binary, CPU, work limit, and process
limits. The checks compare state and edge counts, charged work, and
the JointPromotion counterexample. One work unit below verified
completion, both versions must stop during replay and withhold the
unchecked witness.

The artifact retains wall time, CPU time, sampled child memory, exit
peak memory, and cache counters. Keys and ordinals are logical limits.
Use the measured memory separately to judge the cost of the cache.
Two pairs per setting provide an exploratory comparison.

Compare the indexed traversal with and without the empty-group cache:

```sh
mise run bench:behavioral-projection -- \
  "$(git rev-parse HEAD)" target/authorization-indexed-cache --indexed-empty-cache
```

The campaign alternates fresh processes on one CPU. It checks Medium,
Large, and the held-out spread placement, plus the Approval Recording
control, which falls back to prefix pruning. The Index Cache Control
checks both index activation and cache reuse, including runs with
zero keys or zero ordinals.

Both arms must report the same work, verdicts, graph counts, binding
counts, and prefix rejections. JointPromotion must return the same
replayed failure. Both arms must stop during replay when the budget
falls one unit short. These initial pairs support an exploratory
performance comparison.

To measure how the cache behaves as the same investigation grows, run
the longer profile.

```sh
evidence=$(mktemp -d)
mise run bench:behavioral-projection -- \
  "$(git rev-parse HEAD)" "$evidence/campaign" --representative-indexed-cache
```

This profile runs 30 pairs on Medium, 12 on Large, and three on
Stress. Each pair uses the scope's existing deadline and work limit,
with a 768 MiB cutoff on sampled child RSS. Read the sampled peak memory and
retention counters alongside the time saved. Stress has enough
trials to check repeated completion and observe retention pressure.

For cache comparisons, Lab reports the requested cache strategy and
whether the engine prepared it. A ready cache reports the number of
actions eligible for reuse. A zero-key cap disables retention. A
zero-ordinal cap still permits keys for guards that read no state.
The count of retention-limited groups covers completed groups blocked
by logical caps. It excludes interrupted groups and failures to capture
an uninterned successor value. The existing hit and work counters report
successful reuse.

## Can Workbench find the classes on its own?

The Medium example above names two interchangeable groups. To test
whether an engineer could omit those flags, run the Rust experiment
from the repository root.

```sh
cargo test --release --locked -p model-workbench --features behavioral-reduction-study \
  --test behavioral_reduction discovery::medium_without_supplied_classes -- --ignored --nocapture
```

The experiment starts with the Repaired scenario and AuthorizationSafe.
The owner and guest bindings distinguish U0 and U1. The grant rules
distinguish Administrator. A separate reachability query refers to Viewer,
but this safety check never calls that predicate. This leaves U2 and U3
as one candidate group and Viewer, Role2 and Role3 as another.

Discovery skips any sort above the ordered partition limit of 32 atoms.
For example, a model with 33 roles can still group two zones. The role
field keeps its original labels. The limit applies to the whole sort,
even when only a few members would trade places.

Workbench checks each proposed exchange before using it. The test expects
4,145 representatives and 18,695 generated edges within 500 million work
units, including discovery. The printed duration starts after parsing
and includes query preparation. Use the counts to reproduce the result.
A single duration is only a local observation.

The Rust study can miss valid groups. A declined proposal or a cutoff
gives no safety guarantee. Ordinary CLI checks still require explicit
flags for this reduction.

### Compare inferred groups with explicit groups

Use the same release-mode Lab binary for both checks. Run these commands
from the repository root.

```sh
cargo build --locked --release -p model-workbench-lab --features behavioral-reduction-study
LAB=target/release/model-workbench-lab
python3 examples/authorization-scale/generate.py medium > authorization-medium.model
"$LAB" class-discovery discover authorization-medium.model JointPromotion NoUnexpectedAdmin 500000000
"$LAB" class-discovery explicit authorization-medium.model JointPromotion NoUnexpectedAdmin 500000000 Role:Viewer,Role2,Role3
```

The failure requires a delegation and a review. Swapping users would also
change the identities stored in those endorsements. The ordered key cannot
use that swap while it keeps the endorsements. Swapping ordinary roles still
works. Both commands should report a violation with the same trace digest.

While registering state fields, Workbench records whether every field
uses a kind that an ordered key supports. If so, discovery skips a second
walk over the field types. Otherwise, it charges discovery work to check
the layout before scanning expressions. A set or map rules out an ordered
key even inside an empty sequence. The full planner still checks key size,
nesting depth and the proposed identity groups.

When discovery proposes several groups, Workbench inspects them separately
before searching. It drops a group if the planner cannot lift its swaps
to the retained state. The checker certifies the remaining groups together
before visiting any states. A screening cutoff ends the experiment.

Compare the proposed groups, representative counts, named edges, replay
work and trace digest. Discovery work includes screening and forms part
of both analysis and total work. Subtract it once from the total to compare
the same traversal. Near a cutoff, compare both commands at the same limit
first. Discovery can consume work that explicit checking spends on search.

The Lab timer starts after model preparation and includes processing the
selected groups and hashing any trace. Use fresh process timings for
end-to-end comparisons. A trace digest identifies bytes. The digest alone
cannot establish that a trace is valid.

### Try the safety selector

Which check fits a small work allowance? These Lab commands use the
transactional outbox. A relay sends an entry before its transaction
commits. The `stage` action queues the entry and `relay` sends it.
Compare the trace digests and replay charges for the two checks that
find this violation.

```sh
MODEL=examples/transactional-outbox/inductive_outbox.model
for route in labeled project select; do
  "$LAB" class-discovery "$route" "$MODEL" Speculative DurablePublication 184
done
```

The ordinary check and the selector both find the violation at 184
units. Their `trace_sha256` values match, and each replay takes 90
units. Projection alone runs out of work. The Lab verifies the ordinary
trace with a separate allowance of 184. It records this charge in
`separate_replay_work`. Reduced search includes its own path validation
in `total_work`. Elapsed check time includes both kinds of verification.

Before scanning for interchangeable identities, `select` estimates
how many state fields can vary. With a unique initializer it counts
only fields that actions may write. Otherwise it counts every field.

For guarded actions with at most four varying fields and at most
128 combinations, it skips discovery when unordered fields rule out
symmetry. For ordered layouts it takes this shortcut only with at most
four enums of at most two variants each (three variants if at most two
fields vary). Even three owners can benefit from symmetry when two
independent flags vary. These are experimental cost estimates.

For example, the first reviewer can endorse a change in just one step.

```sh
MODEL=examples/approval-recording/approval_recording.model
for route in labeled select; do
  "$LAB" class-discovery "$route" "$MODEL" Review NeverFirst 160
done
```

Both routes find the same violation at 160 work units. The selector
reports `small_layout` and spends zero work on discovery. Try 159 to
observe the cutoff. Use `discover` to study classes explicitly even
on a small model.

A queue illustrates the risk. Append any of three interchangeable owners
until a four-place queue fills. The experiment counts one varying field,
yet it can take 121 values. Ordinary search and `select` need 1,156 units
to disprove that the queue always has room. Explicit `discover` needs
885, including validation of the counterexample. The regression
`one_queue_can_still_benefit_from_explicit_discovery` also checks a
true invariant that benefits from symmetry.

Try `select` on the Medium commands above without supplying groups.
Here the selector scans for exchangeable identities. The checker must
certify them before searching.

Model preparation scans the write lists and uses temporary storage
proportional to the number of fields. This cost appears in elapsed time
outside the search work count.

If no groups remain, the selector tries projection for guarded updates
when more than four
fields can vary or their domains admit at least 256 combinations.
A map can cross this threshold even in a short model. With no groups
and a relational action, the selector checks ordinarily.

If the dependency check retains every field, projection would still
distinguish every state. The selector chooses ordinary search before
visiting any states and reports `full_key`. In this case `discovery_work`
includes the entire planning cost. An incomplete plan ends the check.

The experimental selector also checks the typed invariant and its
helpers for `head`, `append` and `removeFirst`. Even behind a guard,
these operations fall outside the current totality proof for predicates.
The selector reports `partial_queue_query` and starts ordinary search
without a discovery charge. Guarded writes in actions have a separate
certificate. Compare the [retry timer](../ordered-request-queue/README.md#does-the-guarantee-survive-a-third-slot)
checks for an example. Explicit discovery still reports its own refusals.

These are experimental thresholds. Guard conditions may prevent most
combinations, and a violation may appear early. Choosing `labeled` skips
discovery entirely. A cutoff or refusal ends the run.

For example, can a waiting worker cancel its request and let a second
worker acquire an occupied lease? Compare these checks under one budget.

```sh
MODEL=examples/lease-cancellation/lease_cancellation.model
for route in labeled select; do
  "$LAB" class-discovery "$route" "$MODEL" Safe Exclusive 20000
  "$LAB" class-discovery "$route" "$MODEL" Broken Exclusive 20000
done
```

Both labeled checks stop at the work limit. The selector projects away
the cancellation history. It establishes mutual exclusion in Safe and
finds a violation in Broken. The three fields can represent 432 combinations
because three workers have three phases each, any subset may have canceled,
and the lease can be available or occupied. This estimate guides the choice
of search. The dependency check independently determines which fields
the search may omit.

Now ask whether the lead worker can ever cancel. This time the guarantee
reads the cancellation history. Canceling requires waiting, and a worker
can claim a lease while waiting. The dependency check retains all three
fields, including lease availability.

```sh
"$LAB" class-discovery labeled "$MODEL" Named LeadNeverCanceled 1397
"$LAB" class-discovery select "$MODEL" Named LeadNeverCanceled 1297
"$LAB" class-discovery select "$MODEL" Named LeadNeverCanceled 1298
```

The selector stops one unit short on the second command. The third
finds the same failure as the first. The lead worker requests a lease
and then cancels. Compare the trace digests. The selector spends 495
units on planning and 803 on ordinary checking. Both successful commands
report 275 additional units for separate replay.

Read `labeled_states` only for ordinary checks and `representatives` only
for reduced checks. The three experimental modes emit
`model-workbench-lab/safety-selection/v1`. The existing `discover` and
`explicit` modes retain their original format. None changes the CLI default.

Try a model that needs sets and a map to track repeated requests.

```sh
MODEL=examples/durable-inbox/durable_inbox.model
for policy in Safe Split; do
  "$LAB" class-discovery select "$MODEL" "$policy" AtMostOnce 100000
done
```

Both requests have the same type, but the inbox tracks their effects
in unordered collections. Discovery rules out the ordered key before
search. Both checks use projection with no proposed groups. The atomic
policy holds. The split write permits a repeated effect. Look for a
trace digest and replay work on that second result.

### When do interchangeable queue entries help?

A worker can append a request for any user, only the first user, or
anyone except the first user. How much does the choice matter if
the queue has the same capacity in all three designs?

Run this bounded experiment from the repository root.

```sh
cargo test --locked -p model-workbench --features behavioral-reduction-study \
  --test behavioral_reduction queues::queue_choices_and_first_failures -- --nocapture
```

Read each row as user count, capacity, policy, question, labeled work,
total work for `discover` and total work for `select`. The word `none` means
discovery proposed no group. Labeled work excludes replay. Reduced work
includes it.

* `empty` asks whether the queue stays empty. One append disproves it.
* `space` asks whether there is always room. The shortest failure fills
  the queue.
* `safe` asks whether a full queue contains a request. This deliberately
  simple invariant forces complete exploration.

For three users and four places, unrestricted appends yield
1 + 3 + 9 + 27 + 81 = 121 queues. Renaming users preserves which
positions contain the same identity. Counting those partitions gives
23 representatives. With a single fixed writer only five queues are
reachable. Renaming the unused users saves no states.

The test checks these counts independently, compares concrete failure
traces and replays them. Compare `free empty` with `free safe` at the
same scope. Discovering symmetry can delay a one-step failure even when
it makes a complete search cheaper.

# A round of Byzantine consensus

Six replicas propose zero or one. Each correct replica receives a view
of exactly five distinct senders per phase. It endorses a value after
receiving four matching proposals and decides after receiving four
matching endorsements. A Byzantine sender can withhold messages or
send different replies to different recipients.

Run the fixed input where A and B propose one, C through E propose
zero, and F is Byzantine.

```sh
model=examples/ben-or/one_round.model
model-workbench check "$model" --scenario Default --property Agreement \
  --work-limit 25000000
model-workbench check "$model" --scenario EarlyBoth --property Agreement \
  --work-limit 25000000 --trace ben-or-disagreement.json
model-workbench replay "$model" ben-or-disagreement.json
```

Reducing either threshold to three preserves agreement in the modeled
round with one Byzantine replica. Reducing both admits disagreement.
The `TwoFaults` scenario also admits disagreement under the original
thresholds. Run the complete one-fault baseline by selecting
`AllInputs` with `--work-limit 1000000000`.

## Compare two repairs

Start from the saved disagreement. Both restored guards prevent this
particular execution. The comparison also exhausts each alternative
separately to check agreement throughout the modeled round.

```sh
for alternative in EarlyDecide EarlyEndorse; do
  model-workbench contrast "$model" --mode behavior --property Agreement \
    --baseline EarlyBoth --baseline-trace ben-or-disagreement.json \
    --alternative "$alternative" --work-limit 70000000
done
```

| Alternative | Restored guard | First blocked call |
| --- | --- | --- |
| `EarlyDecide` | Four matching proposals to endorse | 5, `endorseZero(A)` |
| `EarlyEndorse` | Four matching endorsements to decide | 9, `decideZero(A)` |

From the original thresholds, ask sensitivity analysis to remove each
guard separately and then both together.

```sh
mkdir ben-or-sensitivity
model-workbench sensitivity "$model" --scenario Default --property Agreement \
  --rules strictEndorse,strictDecide --pairs \
  --work-limit 70000000 --cell-work-limit 25000000 --trace-dir ben-or-sensitivity
model-workbench replay ben-or-sensitivity/003.model \
  ben-or-sensitivity/003-000.trace.json
```

A joint violation means each single removal still holds, and the pair
admits disagreement. The sensitivity command exits with status 1 for
this result. Replay the pair against its saved derived model.

## Exercise the decision

`NoDecisions` still satisfies agreement. The `SomeoneDecides` and
`EveryoneDecides` queries expose the difference by checking whether
decisions are reachable. Reachability establishes the existence of a
suitable execution. This model covers one round and has no probability,
fairness or termination claim.

The model checks whether a feasible receive view exists at each step.
Honest proposals and replies become available when their send action
runs. Recipients can choose different sender subsets and Byzantine
messages independently. This abstraction omits explicit network queues.
An uncertain reply contributes a sender to a view and contributes
zero votes toward either decision.

Run the independent receive-view oracle with Python 3.13 or newer.

```sh
python3 examples/ben-or/receive_oracle.py
```

The oracle chooses sender identities before choosing message values. Its
columns report the input assignments, reachable states, named edges,
assignments admitting disagreement, assignments violating unanimous
validity, assignments permitting some decision, and assignments
permitting all correct replicas to decide.

With a built native executable, run the fixed cases and independent
witness checks using `mise run check:ben-or -- target/debug/model-workbench`.
Add `--full` after the executable path to include the exhaustive
input scenarios. To qualify the sensitivity and contrast walkthrough, run
`mise run check:ben-or-thresholds -- target/debug/model-workbench`.

Run `mise run check:ben-or-graph` to compare all 144 one-round inputs
across the five threshold and fault scenarios. Each comparison binds
the actual pinned inputs and checks the initial state, every labeled
state and its four property values, and every named transition with
its original replica argument. The engine and Python oracle compute
their graph records independently. The task fails on a differing
record digest, even when the state and transition totals agree.
The engine traversal allows 100 million work units per input.

## Explore a second round

A single weakened guard can preserve agreement in one round and still
permit disagreement in the next. The scheduled model uses two fixed
patterns of receive views. The original thresholds satisfy agreement and
finality on both schedules. Each weakened variant violates both.

```sh
two_round=examples/ben-or/two_round_schedules.model
model-workbench check "$two_round" --all --work-limit 5000000 \
  --trace-dir ben-or-schedules
model-workbench replay "$two_round" ben-or-schedules/RelaxedDecision-Agreement.trace.json
model-workbench replay "$two_round" ben-or-schedules/RelaxedDecision-Finality.trace.json
```

The first witness shows B deciding one in round two while A has a prior
decision for zero. The second shows A overwriting its own decision.
Round two processes B's response before A's, so the model observes both
events. The fixed schedules allow all eligible adoption choices and both
coin outcomes when no estimate qualifies.

Under the original thresholds neither schedule reaches a first-round
decision. The separate unanimous-input control reaches a decision in
round one and exercises a matching decision in round two. The finality
action invariant then checks that every completed step preserves any
earlier decision.

Use `mise run check:ben-or-schedules -- target/debug/model-workbench`
to compare the scheduled graphs and saved traces with the independent
receive tables.

## Can a late vote count in the wrong round?

B needs five distinct senders in the current round before it can
respond. A vote can carry the right value and still belong to the
wrong round. Try the [delayed votes model](delayed_votes.model).

```sh
model=examples/ben-or/delayed_votes.model
model-workbench check "$model" --all --solver exhaustive --work-limit 5000000 \
  --trace-dir delayed-traces
model-workbench replay "$model" delayed-traces/MixedRounds-PrematureDecision.trace.json
model-workbench replay "$model" delayed-traces/Checked-DelayedDecision.trace.json
```

The example starts after the first ten sends of the decision schedule.
A and B endorsed zero. C, D and E sent uncertain votes. Each
`advance` processes a first-round response and sends the next proposal.
B through E can collect proposals from one another and F, who sends
zero in round two. A waits for the five correct proposals to endorse.

Compare the two traces. B through E advance and send four endorsements.
A has yet to finish the first round. B has a choice at this point.

| Receiver | What happens after the first eight actions? |
| --- | --- |
| `MixedRounds` | B counts A's old zero and decides at step 9. |
| `Checked` | A advances and endorses. B counts A's new zero and decides at step 11. |

Both decisions match B's estimate. That check alone misses the defect.
`CurrentQuorum` checks the transition where B responds, before a later
send could hide the missing vote. In `OrderedMixed`, the same broken
rule passes because the imposed order makes A endorse first.

The scheduler releases a prefix of the replicas from the alphabetical
order within each phase. Compare `Ordered`, `Checked` and `Unordered`
to allow zero, two or all five replicas to progress independently.
The experiment fixes the receive views and follows only B's second
response. It demonstrates premature progress. It makes no claim
about conflicting decisions or eventual agreement across schedules.

## What changes when each replica advances independently?

The [replica rounds model](replica_rounds.model) starts after the
same ten sends. Each participant finishes its own round and immediately
offers its next proposal. Old proposals remain available to participants
that still need them. After round one, A hears the five correct
proposals. B through E hear one another and F. F proposes zero in
round two and one in round three. Every later response uses five
current endorsements from A through E.

Run the following checks with a native build. The first invocation
returns exit code 3 when it reaches the work limit. Inspect the completed
rows and the unresolved rows separately.

```sh
model=examples/ben-or/replica_rounds.model
model-workbench check "$model" --all --solver exhaustive --work-limit 50000000
model-workbench check "$model" --scenario ThreeAll --property Agreement \
  --solver exhaustive --work-limit 700000000
model-workbench check "$model" --scenario WeakTwo --property KeptDecision \
  --solver exhaustive --work-limit 50000000 --trace kept.json
model-workbench replay "$model" kept.json
```

Compare the number of states in the completed agreement searches.
Each row adds a round. Each column releases more replicas from the
per-phase ordering. In the middle column, A and B progress independently
while C, D and E retain their relative order.

| Rounds | Ordered | A and B free | All five free |
| --- | ---: | ---: | ---: |
| One | 32 | 90 | 162 |
| Two | 762 | 1,872 | 3,504 |
| Three | 15,422 | 36,614 | 68,406 |

With 50 million work units the first two rows complete. The last row
requires more work in each column. A larger budget of 700 million
units completes all three. These counts cover the specified receive
views and coin choices. Arbitrary sender sets and unbounded termination
remain outside this experiment.

The weaker rule lets A decide zero in round one. By step 11, B can
decide one. A separate execution tests whether A keeps its earlier
decision even after receiving enough votes to decide one. Merely
showing that A adopted one as its next estimate would be insufficient.
A coin toss can produce that estimate without a decision quorum.

Run `mise run bench:ben-or-rounds -- REVISION NEW_EVIDENCE_DIR` to
measure each check in a fresh process and replay the five witnesses.
The task compares the results with independent local histories, then
tests a mutant that overwrites a prior decision. It records elapsed
time, CPU time, peak memory and deterministic work. Each process has
a 768 MiB sampled memory ceiling. Checks have 60 seconds and replays
have 30 seconds. These are single observations for locating a resource
boundary. Use repeated matched trials for performance comparisons.

## Check the decision schedule in TLA+

At the checkout root, use the pinned Apalache installation and the
[pinned TLC build](../two-phase-commit/tlc/README.md). Set `TLC_JAR` to the path of `tla2tools.jar`. Run on Linux
with a new output directory.

```sh
mise run check:ben-or-schedules -- target/debug/model-workbench
mise run oracle:ben-or -- "$(git rev-parse HEAD)" target/ben-or-control "$TLC_JAR"
```

The first command checks the native model and replays its witnesses.
The second checks [DecisionSchedule.tla](DecisionSchedule.tla) against
the same independent receive tables. TLC enumerates both complete graphs.
Each has 359 states and 456 edges, even though only one permits
disagreement. The checker compares every state and directed edge.

One TLA+ transition is one Workbench action. In each round, five
broadcasts precede five endorsements and five responses. Replicas
1 through 5 represent A through E. Sender 6 represents F and supplies
recipient-specific messages. Each view contains five distinct senders.
The initial estimates are one for A and B and zero for C through E.
The value 2 represents uncertainty. The endorsement and adoption
thresholds stay at four and two. When neither value qualifies for
adoption, both coin choices are possible.

| Decision threshold | Apalache query | Expected result |
| --- | --- | --- |
| Four | Agreement through step 30 | No disagreement within the bound |
| Four | Nobody decides through step 26 | B decides at step 26 |
| Three | Agreement through step 25 | No disagreement within the bound |
| Three | Agreement through step 26 | A and B disagree |

The second query checks that the original rule still lets someone decide.
The last two locate the earliest disagreement. Inspect `results.json`
for the checked action lists and the case directories for the original
witnesses. Each step must follow the independent receive rules. This
comparison covers the fixed decision schedule only. It establishes
neither termination nor agreement across arbitrary schedules.

## Check why the endorsement quorum preserves agreement

The [quorum lemma](quorum_induction.model) isolates endorsement agreement
in one round. Five honest senders can each endorse one value. A single
faulty sender can endorse both values to different recipients and counts
at most once toward each decision. Four votes therefore require three
honest endorsements. Two such groups must share an honest sender, which
cannot endorse both. Honest endorsements can take either value in this
lemma. The one-round protocol above also checks proposals and requires
receiving five messages before a decision.

```sh
model=examples/ben-or/quorum_induction.model
model-workbench check "$model" --all
model-workbench check "$model" --scenario ThreeVotes --property Agreement \
  --trace quorum-disagreement.json
model-workbench replay "$model" quorum-disagreement.json
```

With three required votes, two disjoint pairs of honest senders suffice.
The faulty sender can endorse both values. The replay shows four honest
endorsements and two conflicting decisions.

The experimental Lab command can separately check one-step induction.

```sh
cargo run --locked -p model-workbench-lab --features checked-induction-study -- \
  induction "$model" FourVotes BackedAgreement 1000000 1000000
```

`Agreement` holds under exhaustive checking. One-step induction starts
from every state satisfying `Agreement`, including unreachable states
that record a decision without the required endorsements.
`BackedAgreement` also requires single endorsements and the evidence
behind each decision. Workbench checks the initial state
and every action's preservation proof independently. This lemma covers
one endorsement round. The scheduled and independent-round examples
cover message timing and progress through later rounds.

## Measure the investigation

To check whether the three-round two-free search has finished, run the
independent-round benchmark with its completion-boundary option.

```sh
mise run bench:ben-or-rounds -- REVISION NEW_EVIDENCE_DIR --completion-boundary
```

The benchmark derives the completion budget from a full `ThreeFree`
run, then repeats at that budget and one work unit below. The lower
budget must report an unresolved cutoff even if it reaches the same
states and edges as the completed run. The report retains all three
outcomes and their work in `completion-boundary.json`.

Use `mise run bench:ben-or -- REVISION WEB_DIST NEW_EVIDENCE_DIR`
for the native and browser latency campaign. The command takes an exact
checkout revision and a local distribution from that revision. It
records fresh-process native checks, witness replay, and the first and
repeated checks in a Chromium or WebKit Worker. It reports Worker
startup separately and includes an independent preparation request.
Browser receipts report observed WASM linear memory at completion.
Native receipts report process peak RSS.

The campaign checks the browser results against the native receipts.
It measures representative cases at each of the documented budgets and
runs the complete input qualification separately.

Compare the existing quorum guards with equivalent `cardinality`
guards using
`mise run bench:ben-or-cardinality -- REVISION NEW_EVIDENCE_DIR`.
Both variants use the same native executable, work limits and selected
queries. The comparison checks graph counters and strictly replays
both versions of each counterexample. The saved report includes logical
work, wall time, CPU time and peak process RSS for each arm.

On revision [`db371f7`](https://github.com/asimihsan/model-workbench/commit/db371f750098250b30bb8ccf4fbc4ccfd0a6ca8b),
the five-trial campaign measured these median check times.

| Investigation | Native fresh process | Chromium fresh / warm Worker | WebKit fresh / warm Worker |
| --- | ---: | ---: | ---: |
| Scheduled two-round agreement | 36 ms | 123 / 24 ms | 105 / 25 ms |
| Fixed one-round agreement | 143 ms | 239 / 148 ms | 216 / 138 ms |
| Exhaustive one-round agreement over all honest inputs | 4.24 s | 4.77 / 4.67 s | 4.34 / 4.26 s |

The scheduled checks met the 100 ms feedback goal in a warm browser
Worker. The two scheduled failure cases also replayed in 15–18 ms
median in the browser. The fixed native one-round sensitivity matrix
took 628 ms median. The exhaustive all-input check belongs in the
separate qualification pass.

In six paired trials per case, replacing the two quorum helpers with
`cardinality` cut the native all-input agreement check from 4.23 s to
3.43 s median and from 313.8 to 279.2 million work units. All seven cases
retained the same graph counters. The three failure cases retained the
same concrete witnesses. These timings describe one runner and the
declared scopes.

The example draws on [Ben-Or's 1983
paper](https://doi.org/10.1145/800221.806707) and [Igor Konnov's
Apalache case study](https://protocols-made-fun.com/ben-or.html).

### Match the independent-round transition graph

`ReplicaRounds.tla` gives the independent-round example an external
encoding with the same fixed receive views. Each correct replica finishes
one stage at a time, the old messages remain available to lagging replicas,
and the first decision persists. A two-round execution takes at most 15
named actions. A three-round execution takes at most 25.

Run these controls with the pinned Java toolchain, the same TLC build and Apalache
0.63.0.

```bash
mise run oracle:ben-or-round-graph -- /tmp/round-tlc --tlc /path/to/tla2tools.jar
mise run oracle:ben-or-round-apalache -- /tmp/round-apalache
```

The TLC control matches every decoded state and successor against the
separate receive-history oracle. It also changes the third-round faulty
vote and verifies that the semantic comparison rejects it. The mutant
leaves the state and edge counts unchanged.

The Apalache control checks both weakened scenarios through depth 10
and finds disagreement at depth 11. It validates each returned edge
against the receive histories and converts the exact external execution
to a Workbench trace. Verify a saved execution against the original
model with `model-workbench replay`.

Pass `--cli /path/to/model-workbench --revision COMMIT` to the Apalache
task to run strict native replay within the campaign. Use a binary with
that full revision in its build stamp. The task also changes the last
recipient while preserving the original destination and requires
Workbench to reject that edge.

### Compare fresh-process solving latency

Run the matched comparison from a clean checkout with its revision-stamped
native release binary and the pinned Apalache distribution.

```bash
mise install --locked 'github:apalache-mc/apalache'
WORKBENCH_BEN_OR_CLI=/path/to/model-workbench \
  mise run bench:ben-or-compare -- "$(git rev-parse HEAD)" /tmp/round-comparison
```

Each trial alternates which checker starts first. Both run on one CPU
with a 60-second wall allowance and a 768 MiB sampled RSS ceiling.
Apalache also has a 512 MiB Java heap limit. Workbench uses an exhaustive
search with a separate deterministic work allowance.

For the weakened rules, compare time to solve and validate the first
disagreement at depth 11. Use the positive translation or validation
time and the strict replay time alongside the checker process time.
The mutated-recipient replay is a separate control. For the strict
rules, compare completed checks only. The external queries cover the
15- and 25-action horizons established by the independent history
oracle. Workbench reports complete graph exhaustion separately. An
unfinished check stays in the receipt with its resource boundary.

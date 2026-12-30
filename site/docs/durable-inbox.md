# Commit a request once across retry and recovery

A sender retries a request because it did not receive an acknowledgement. The receiver may already have changed durable state. If it applies the effect again after recovery, the application can charge twice, reserve twice, or issue a duplicate job. **Which state must commit together, and which history must survive a crash?**

[Compare three SQLite recordings in your browser](recording-tutorial.md).
Find the first difference between the receiver and its design, then
check whether a matching receiver can still charge twice.

This model extends [the single-request retry example](models/retry-ack.md) to two independent request identities and an explicit commit/acknowledgement boundary. It follows the deduplication and idempotency reasoning in [*Designing Data-Intensive Applications*](https://dataintensive.net/), chapter 8, “Exactly-Once Message Processing Revisited.” It is an executable abstraction of a durable inbox, not a transcription of a database or messaging product.

## Give every variable a storage role

| Variable | Meaning and survival rule |
| --- | --- |
| `requests` | Submitted identities that the sender may deliver repeatedly. It survives receiver restart. |
| `inbox` | Deduplication markers. Durable under Safe; the Forgotten control loses them on crash. |
| `effects` | Identities whose application effect is currently stored. Durable under Safe; LostEffect clears it on crash. |
| `pending` | Either `Idle` or `AwaitingMarker(request)`. One split write can be pending. Every crash clears it. |
| `phase` | `Running`, `Down`, or `Restarted`. Only a running receiver can crash. |
| `acknowledged` | Persistent observer of promises already sent to the client. A receiver cannot erase its obligation by restarting. |
| `applications` | Persistent observer counting actual effect applications: Never, Once, or Repeated. |
| `duplicateAfterRecovery` | Observer confirming a deduplicated delivery after recovery is reachable. |

Observer survival is a proof discipline. The application counter records what happened even when a deliberately broken storage policy loses its own state. If the counter reset on crash, forgetting a duplicate could make a broken design appear safe.

There are exactly two identities and at most one receiver crash. Each identity denotes one immutable operation; reusing an ID for a different payload is outside the model. No payload, filesystem, log replay algorithm or real network queue is represented.

## Put the atomic boundary in the source

The safe receive operation writes the application effect and deduplication marker in one modeled transaction:

```text
  action commit(r: Request) when phase != Down and r in requests and not (r in inbox)
    and policy != EffectFirst {
    effects := effects union {r}
    inbox := inbox union {r}
    applications := put(applications, r, next(applications[r]))
  }
```

The observer update is atomic with the modeled application event. It does not represent a third production database write. A repeated delivery after the marker exists uses `duplicate`, which changes no application state. An `ack` action is separate and can occur only after the marker exists.

Separating commit and ACK admits the important failure window: the effect and marker commit, the receiver crashes before ACK, and the sender later retries. `CrashBeforeAck` finds a crash state with committed work and no acknowledgement. `RecoveredBoth` finds a complete safe execution in which both identities are acknowledged and a duplicate is handled after recovery. These are existence checks, not claims that recovery or acknowledgement will eventually happen.

## Break one assumption at a time

| Scenario | Changed rule | Expected result |
| --- | --- | --- |
| Safe | Effect and inbox marker commit atomically; both survive crash. | AtMostOnce and AckedEffect hold. |
| Split | Apply the effect, then record its marker in another action. | AtMostOnce fails after a crash between writes. |
| Forgotten | Commit atomically but keep the marker only in volatile memory. | AtMostOnce fails after recovery and redelivery. |
| LostEffect | Persist the marker but lose the effect on crash. | AckedEffect fails after an acknowledged result disappears. |

The shortest Split failure has five actions: submit, apply, crash, recover, apply again. The first effect survives; its pending marker does not. Forgotten also fails in five: submit, commit, crash, recover, commit again. LostEffect fails in four: submit, commit, ACK, crash.

`AtMostOnce` requires that no observer count reaches Repeated. It says nothing about whether every submitted request executes at least once. `AckedEffect` requires every acknowledged identity to retain its stored effect in every subsequent state. This is why LostEffect can fail immediately at crash, without waiting for another request.

```{workbench-tutorial} durable-inbox
```

Checks of the broken scenarios deliberately exit with status **1**. Replay validates the saved sequence and its source identity. A later safe state cannot erase a previously found safety violation.

## Check which properties catch each fault

Each changed policy has an activation query for one request. Split reaches
a pending marker after it applies the effect. Forgotten reaches a crash
state with an acknowledged effect and no marker. LostEffect reaches a crash
state with an acknowledged marker and no effect. All three targets are
unreachable in Safe.

Run the matrix from the repository root. Workbench creates the output
directory, so choose a path that does not exist yet.

```sh
cargo run --locked -p model-workbench --example mutation_matrix -- \
  --durable-inbox target/inbox-mutations
```

The JSON on stdout contains both verdicts, the activation results, and
the score for each property. The directory holds the exact model used
by the runner and the strictly replayed traces. Trace names pair the
property or activation check with the reference or changed scenario.

`AtMostOnce` detects Split and Forgotten. `AckedEffect` detects LostEffect.
`Defined` holds even when all three faults are exercised. Its survival
shows that it offers no protection against these particular faults.
The runner reports a cutoff as inconclusive when it prevents a cell
from being scored. Each detected cell also reports the result of
following the original failure under Safe when a contrast is available.

## Evidence and limits

| Scenario | Complete states | Named edges | Shortest failure |
| --- | ---: | ---: | --- |
| Safe | 60 | 176 | None for the checked invariants |
| Split | 154 | 442 | 5 actions, repeated effect |
| Forgotten | 144 | 440 | 5 actions, repeated effect |
| LostEffect | 100 | 320 | 4 actions, missing acknowledged effect |

An independent direct-state oracle uses two-bit sets and integer counters rather than the DSL evaluator. Tests compare complete graph counts, independently validate every named witness edge and argument, compare shortest failure distances, and replay both failure and successful recovery witnesses.

No fairness is assumed. Requests may remain unsubmitted, a receiver may stay down, and an enabled acknowledgement may never be chosen. We therefore claim bounded **safety**, and separately demonstrate useful possible executions. We do not claim exactly-once delivery or unconditional completion. Multiple crashes, marker garbage collection, changing request payloads, concurrent effects inside a storage transaction and external nontransactional side effects need additional models.

The crash action is intentionally atomic: it loses the selected volatile state in one step. The Safe transaction is also atomic. A production implementation must justify that abstraction using the actual storage transaction and durability contract; Workbench does not prove those mechanisms merely because the model uses them.

## Run the crash case against SQLite

On Linux or macOS with Python 3.11 or newer, run the compiled native example with the local
SQLite receiver test from the repository root.

```sh
cargo build --locked -p model-workbench --example inbox_case
python3 -B examples/durable-inbox/conformance/run.py \
  --workbench target/debug/examples/inbox_case --revision "$(git rev-parse HEAD)"
```

The native example finds and strictly replays a five-call schedule.
The supervisor runs it against a fresh database for each receiver.
It waits for the first delivery's commit, checks the stored effect,
and kills only that receiver while it is waiting to acknowledge the
request. A fresh receiver handles the retry. Independent read-only
queries count actual effect rows through all six checkpoints.

Both receivers suppress a repeat on the same connection. After
restart, the receiver with a durable marker matches the model.
The variant with a temporary marker reports a second effect at call
five. The paired command exits successfully only when it sees both
outcomes at the expected boundaries.

This test covers one controlled receiver-process death after commit.
A different database, machine failure, or concurrent transaction
would require a separate test.

## Compare a recording with two policies

Run the independent SQLite schedules from the repository root.

```sh
python3 -B examples/durable-inbox/conformance/recording_cases.py \
  --revision "$(git rev-parse HEAD)"
```

The runner sends delivery requests, waits at the write boundaries, and
queries the effect rows and markers from a separate database connection.
It compares the saved observations with a reference for the model's
pre-acknowledgement actions. The reference is bound to the model's source
digest. The earlier native example runs separately.

At the first delivery in the split-write recording, the effect exists
and its marker is missing. The split policy permits that intermediate
state. The atomic policy expects the marker at the same boundary and
reports its first mismatch there. After restart, the retry applies the
effect a second time. Matching the split policy explains the execution
and leaves the model's at-most-once violation visible.

The controls also complete the marker before crashing and deliver a
second identity after restarting. The new row confirms that the
restarted process wrote to the database under observation.

## Run a model path from Rust

The experimental `model-session-study` feature accepts typed `SessionCall`
values in Rust tests. Prepare a scenario and invariant once, bind its
configuration, and call `SessionInstance::run` with a work limit. The
result retains the initial state and each completed transition and
invariant evaluation. A failed call leaves the previous checked prefix
available for diagnosis.

`verify_prefix` checks the exact model source, scenario, property, and
configuration. It reevaluates the original initialization and transition
predicates and each recorded invariant value. A prefix can hold the
invariant throughout. Ordinary counterexample replay still requires an
endpoint that establishes the reported result.

Typed values use qualified atom identities and positional record fields.
Records with the same field types share a representation. Collections
and values follow the model's existing finite domain rules.

### Reproduce the same caller inputs before and after a repair

Run the Rust receiver controls from the repository root.

```sh
cargo test --locked -p model-workbench --features model-session-study \
  --example inbox_sessions
cargo run --locked -p model-workbench --features model-session-study \
  --example inbox_sessions
```

The calls come from a saved retry sequence. They tell the receiver to
deliver a request and let it choose whether to apply or deduplicate it.
The test checks the same sequence with and without durable markers.
It saves the actual replies and observed application counts, then
rechecks each recording against the model.

The effects-and-replies comparison first detects the volatile marker
defect at retry, when the application count reaches two. Checking the
durable marker also exposes the earlier discrepancy at the first commit.
A same-process retry with the volatile implementation still deduplicates.

### Find a shortest reproducing subsequence

Reproduce the original failure first. Then use
`model_workbench_conformance::subsequences::shortest` with an attempt
limit. Supply a trial that checks model legality, starts a fresh receiver,
and classifies the same failure by request identity and observed effect.

The search checks shorter subsequences first and retains the positions
of a reproducing result in the original schedule. An unresolved trial
or exhausted attempt allowance leaves the minimum open. The number of
subsequences grows exponentially with the schedule length.

The seeded Inbox test rules out every subsequence shorter than five
commands before reproducing the same duplicate. It replays the
five-command sequence against the repaired receiver and checks that the
duplicate no longer occurs.

```sh
cargo test --locked -p model-workbench --features model-session-study \
  --example inbox_sessions the_seeded_duplicate_has_no_shorter_reproducing_subsequence
```

### Target a same-process retry

Run the seeded and directed campaigns with the same three-command
allowance.

```sh
cargo run --locked -p model-workbench --features model-session-study \
  --example inbox_sessions -- --live-retry-controls
```

The directed campaign submits, delivers, and retries each request
identity while the receiver stays online. Its defective receiver replies
that it deduplicated the retry while recording a second effect. The
atomic and volatile-marker controls each retain one effect from the
same calls. The report includes the observed reply, application count,
and independently checked mismatch for each failing identity.

(inbox-observation-controls)=
### Check what your observations can detect

Run eight controls for the observation mapping.

```sh
cargo run --locked -p model-workbench --features model-session-study \
  --example inbox_sessions -- --observation-controls
```

Omitting the first request's application count can hide a duplicate effect
even when the receiver replies that it deduplicated the request. Reading
only effects and replies can hide a volatile marker during a same-process
retry. After a crash, that same omission delays detection until redelivery.

Swapping the identities of two effect counts can hide a misattributed
effect or falsely reject a correct receiver. Reusing an earlier snapshot
can hide a duplicate until a later observation. Reusing a previous reply
can hide an incorrect reply even when storage is observed correctly.
The report keeps the original and changed observations and identifies
the donor step for stale data.

These are deterministic in-memory controls. The separate SQLite experiment
reads durable rows and markers through another connection and tests the
same stale and misidentified count failures.

### Inspect an intermediate state from Rust

The experimental Rust session can evaluate a named condition at the
current state. Prepare `AtMostOnce` as the session invariant and
`CrashBeforeAck` as a separate predicate. After `submit`, `commit`,
and `crash` in `Safe`, the predicate is true. The worker is down,
the marker exists, and no request has been acknowledged.

Request the predicate in `SessionModel::prepare_with_predicates` and
call `session.evaluate_named("CrashBeforeAck")` after stepping the
model. It uses the session's pinned configuration and remaining work
allowance. This observation applies to the current state. The ordinary
check still establishes whether the condition is reachable in the
selected scenario.

### Recheck a saved SQLite recording

Use the [recording tutorial](recording-tutorial.md) to check the captured
crash and retry against both write policies. A comparison can establish
where the receiver first differed from the model. For Durable Inbox, the
first missing marker precedes the later duplicate effect.

### Keep several possible histories

A partial observation can match several model states. Keep all compatible
histories until a later observation distinguishes them. A checker that
chooses just one can reject a valid recording.

The experimental Rust matcher checks the initial observation against
initial states. At each later step, the adapter lists permitted grounded
calls and compares their destinations with the recorded observation. It
can leave a missing field unconstrained or reject it as required input.
The adapter chooses explicitly whether a step allows the state to stay
the same without a named action.

An empty history set establishes disagreement after the scan completes.
If a work or storage limit interrupts the scan, the result is unresolved
and the matcher retains the last fully checked prefix.

## Read the executable source

```{workbench-examples} durable-inbox
```

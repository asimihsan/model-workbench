# Can a retry apply a request twice?

A service applies a request, then crashes before acknowledging it.
An acknowledgement tells the sender the receiver has accepted the request.
Without that reply, the sender may retry after the service restarts.
How can the service tell it has already applied this request?

In the [model](durable_inbox.model), the safe receiver commits a durable
record of the request in the same transaction as its effect. After
restart, the receiver can look up the record and skip applying the
effect again. The `Forgotten` receiver loses that record on crash.

## Check the crash and retry

From the repository root, build the CLI and check the safe policy.

```sh
cargo build --release -p model-workbench-cli
cli=target/release/model-workbench
model=examples/durable-inbox/durable_inbox.model
"$cli" check "$model" --scenario Safe --property AtMostOnce
"$cli" check "$model" --scenario Safe --property CrashBeforeAck
```

`AtMostOnce` holds over the 60-state safe graph. `CrashBeforeAck` finds
a reachable state with committed work and no acknowledgement. The
reachable state shows the check includes this crash window.

Now check the receiver that forgets its record. The first command
finds a violation and exits with status 1. The second validates the
saved sequence of submit, commit, crash, recover, and commit again.

```sh
traces=$(mktemp -d)
"$cli" check "$model" --scenario Forgotten --property AtMostOnce \
  --trace "$traces/forgotten.json"
"$cli" replay "$model" "$traces/forgotten.json"
```

The safety result covers two request identities and at most one crash.
The [Durable Inbox guide](../../site/docs/durable-inbox.md) explains the
commit boundary, recovery evidence, and modeled failure policies. The
[worked examples catalog](../catalog.json) lists related models.

## Crash between the effect and the deduplication record

If the receiver writes in two transactions, it can die after applying
the request and before recording that it was applied. The lab runs
the native replayed `Safe` and `Split` schedules against fresh SQLite
databases and observes what a separate database connection can read.

```sh
cargo build --release -p model-workbench --example inbox_case
python3 -B examples/durable-inbox/conformance/split_run.py \
  --workbench target/release/examples/inbox_case --revision "$(git rev-parse HEAD)"
```

At the crash boundary, both databases have one effect. Only the atomic
receiver has a record of the request. After the restart and retry, the
atomic receiver still has one effect and the split receiver has two.
The lab also lets the split receiver finish its record before the crash.
That control skips the duplicate when the request is retried.

Follow the [recording tutorial](../../site/docs/recording-tutorial.md)
to save these observations and identify the first disagreement with
the atomic model.

## Replay a shortened failure against SQLite

Run `mise run conformance:inbox` to generate a crash-and-retry schedule
and reduce it by deleting commands. The task runs both the original
and reduced schedules against fresh SQLite databases for both
receivers. It compares each persisted effect, marker, process phase,
and delivery reply with the generated recording.

The shortened schedule still applies the same request twice when the
deduplication record disappears on restart. The atomic receiver applies
it once under each schedule. The task retains the independent observations
in `inbox-sqlite-minimization.json`.

## Compare cached and uncached safety checks

The research Lab can compare the same dependency projection with and
without caching action groups that generate no successors. Build
the Lab with `behavioral-reduction-study` and set `LAB` to that
executable. Run the two arms with the same work allowance.

```sh
model=examples/durable-inbox/durable_inbox.model
"$LAB" projection projected "$model" Safe AtMostOnce 5000000
"$LAB" projection projected-empty-cache "$model" Safe AtMostOnce 5000000
"$LAB" projection projected "$model" Forgotten AtMostOnce 5000000
"$LAB" projection projected-empty-cache "$model" Forgotten AtMostOnce 5000000
```

The regression checks equal results and logical work, and requires
strict replay of the failure in `Forgotten`. The cached report
also shows how many empty groups were reused and their logical
charge. Use elapsed time and resident memory from matched fresh
processes to evaluate the implementation cost.

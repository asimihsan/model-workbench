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
[worked examples catalog](../../site/docs/examples.md) lists related models.

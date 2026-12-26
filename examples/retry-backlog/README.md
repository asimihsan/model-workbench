# Why can the queue stay stuck after overload clears?

Imagine a service with one worker and a waiting list for two jobs. When
a caller sends the same request again after waiting too long, that
second attempt is a retry. A job can still be on the list after its
caller gives up. The model starts with two such retries on the list
and one fresh request waiting outside it.

Once overload clears, the worker can serve another job. Will that be
enough for the fresh request to finish?

## Find a run that finishes

From the repository root, build the CLI and check the
[model](retry_backlog.model).

```sh
cargo build --release -p model-workbench-cli
cli=target/release/model-workbench
model=examples/retry-backlog/retry_backlog.model
"$cli" check "$model" --scenario SharedCapacity --property FreshCompleted
```

The checker finds a run that clears the overload, frees a slot, admits
the fresh request, and eventually serves it. Admission means adding the
request to the worker's queue. Completion means the worker has served it.

## Find a run that gets stuck

```sh
trace=$(mktemp -d)/retry.trace.json
"$cli" check "$model" --scenario SharedCapacity --property FreshCompletes \
  --trace "$trace"
"$cli" replay "$model" "$trace"
```

The check reports `violation` and exits successfully because the model
expects that outcome. Replay checks the saved execution. In its loop,
the worker serves an expired retry,
then another retry fills the slot. Those steps can repeat forever. Between
them, `admit()` could add the fresh request. Once the slot fills, an
admission attempt leaves the state unchanged. Weak fairness requires an
action to run if it stays able to change the state. Admission loses that
opportunity each time a retry refills the queue.

## Change one assumption at a time

First ask what happens if the scheduler guarantees admission even when
the opportunity to add the request keeps coming and going.

```sh
"$cli" contrast "$model" --property FreshCompletes \
  --baseline SharedCapacity --alternative StrongAdmission \
  --baseline-trace "$trace"
```

Then keep the original scheduling guarantees and change the queue
policy. Once only one retry remains, the queue reserves the open slot
for the waiting request.

```sh
"$cli" contrast "$model" --mode behavior --property FreshCompletes \
  --baseline SharedCapacity --alternative ReservedCapacity \
  --baseline-trace "$trace"
```

Stronger admission fairness excludes the original loop by requiring
an admission that changes the queue. Slot reservation blocks the retry
that refills the open slot. Read each contrast report's separate result
for the alternative.
Those checks exhaust the finite model and establish progress under their
respective assumptions. The scope covers one worker, two slots, one
waiting fresh request, and a continuing supply of expired retries.

The [Python oracle](check_retry_backlog.py) enumerates both finite graphs
and verifies the response property under each policy. The native test
replays a selected loop that includes a named admission attempt with no
state change.

The example draws on the overload and recovery analysis in
[Analyzing Metastable Failures](https://doi.org/10.1145/3713082.3730380).

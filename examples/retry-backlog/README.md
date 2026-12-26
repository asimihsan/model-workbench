# Why can the queue stay stuck after overload clears?

The worker's two queue slots contain retries for requests whose callers
have already given up. A new request is waiting for a slot. When the
overload clears, the worker can drain the queue, but another expired
retry can take each slot that opens up.

In one execution the worker serves an expired retry and another retry
fills the slot. This repeats forever. Admission for the new request is
possible between those two calls. A rule that guarantees service only
for continuously enabled actions permits this loop. An admission
attempt while the queue is full changes nothing.

## Compare scheduling and admission

From the repository root, build the CLI and check the
[model](retry_backlog.model).

```sh
cargo build --release -p model-workbench-cli
cli=target/release/model-workbench
model=examples/retry-backlog/retry_backlog.model
"$cli" check "$model" --all
```

Compare the shared queue with a scheduling guarantee for admission
that applies even when the opportunity occurs intermittently.

```sh
"$cli" contrast "$model" --property FreshCompletes \
  --baseline SharedCapacity --alternative StrongAdmission
```

Then keep the original scheduling guarantees and change the queue
policy. Once only one retry remains, the queue reserves the open slot
for the waiting request.

```sh
"$cli" contrast "$model" --mode behavior --property FreshCompletes \
  --baseline SharedCapacity --alternative ReservedCapacity
```

Stronger admission fairness excludes the failure by requiring admission
to run. Slot reservation excludes it by blocking the refill with a retry.
Each alternative also has an independent holding verdict. These checks
cover one worker, two slots, one waiting fresh request, and a continuing
supply of expired retries.

The [Python oracle](check_retry_backlog.py) enumerates both finite graphs
and verifies the response property under each policy. The native test
replays a selected loop that includes a named admission attempt with no
state change.

The example draws on the overload and recovery analysis in
[Analyzing Metastable Failures](https://doi.org/10.1145/3713082.3730380).

# Can both on-call workers go offline?

Ada and Ben share an on-call shift. Either can go offline if the other
stays online. Each person uses a transaction that reads the other
person's availability and updates only their own record. A transaction
groups operations into one change. A snapshot is the view of the records
that the transaction reads. A commit makes its update visible.

Suppose Ada and Ben both start while both are online. Each sees someone
else on duty. Ada commits her change first. What happens when Ben commits
using the view he read earlier?

## Check the two policies

From the repository root, build the CLI and run the declared checks.

```sh
cargo build --release -p model-workbench-cli
cli=target/release/model-workbench
model=examples/write-skew/write_skew.model
"$cli" check "$model" --all
```

Under `Snapshot`, both reads happen before either commit. The commits
update different records, so both can succeed. At action four nobody is
online. This is *write skew*. Each change passes its own check against an
older view, and the two changes together violate a shared rule.

`ReadValidated` checks that the other worker is still online as part of
the atomic commit. Compare the same attempted schedule under that policy
and replay the saved failure.

```sh
traces=$(mktemp -d)
"$cli" contrast "$model" --mode behavior --property SomeOnline \
  --baseline Snapshot --alternative ReadValidated --trace-dir "$traces"
"$cli" replay "$model" "$traces/01-baseline.trace.json"
```

The first three calls can still occur. Validation blocks the fourth call,
the second commit. The worker can abort from that state. The stale-read
checks require a worker who previously saw the other online and whose
abort happens after the other goes offline. A worker who already saw
the other offline at the start exercises a different reason to abort.

The separate search under `ReadValidated` checks all 14 reachable states
of this roster and finds at least one worker online in each. Positive
checks show both workers can read before either commits, and a commit
can succeed. The model has two workers, one transaction per worker,
and an atomic validation and update. Its guarantee is availability in
this finite roster.

## Independent check

Forgejo compares the complete TLC graphs with an independent Python
enumerator. Both report 14 named transitions. The snapshot policy has
13 states and the validated policy has 14. The native Workbench check
compares graph counts, strictly replays every saved witness, and checks
its grounded edges against those graphs. The comparison rejects a trace
from another policy even when the same sequence of calls is legal in
both.

Apalache also checks the TLA+ model at specified depths. It finds the
snapshot violation at depth four after finding none through depth
three. The validated policy has no failure through depth four in
Apalache. TLC and Workbench separately exhaust its finite graph.

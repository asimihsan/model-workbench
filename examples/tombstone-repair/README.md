# Can replica repair bring back a deleted key?

A primary and follower store the same key. A delete writes a
**tombstone**, a record that the key was deleted. Repair uses this record
to distinguish an intentional deletion from a missing value. Compaction
can discard the tombstone once the follower has also recorded it.

In the [model](tombstone_repair.model), local compaction can discard
the tombstone immediately. Predict what repair will do if the follower
still has the original value.

## Check the two policies

From the repository root, build the release CLI and run the model's
declared checks.

```sh
cargo build --release -p model-workbench-cli
cli=target/release/model-workbench
model=examples/tombstone-repair/tombstone_repair.model
"$cli" check "$model" --all
```

Under local compaction, `deleteKey → compact → repair` brings back
the original value. To see where the same attempted calls stop when
compaction waits for the follower, run behavioral contrast.

```sh
traces=$(mktemp -d)
"$cli" contrast "$model" --mode behavior --property NoResurrection \
  --baseline LocalCompaction --alternative AcknowledgedCompaction \
  --trace-dir "$traces"
"$cli" replay "$model" "$traces/01-baseline.trace.json"
```

The acknowledgement policy blocks the second call, `compact()`,
because the follower still has the original value. The independent
alternative check reports that `NoResurrection` holds over seven
reachable states. The positive reachability checks show that
compaction can still occur after replication and that a newer
replacement can converge under either policy.

This finite model assumes one follower that keeps its progress and a
single, ordered write history. The [Python oracle](check_tombstone_repair.py)
enumerates both graphs independently and checks the shortest failure,
blocked schedule and replacement behavior.

The example draws on the discussion of lag, repair and deletions in
[the chapter on replication in *Designing Data-Intensive Applications*](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781491903063/ch05.html).

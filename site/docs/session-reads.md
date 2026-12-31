# Read your own write after failover

A resident publishes an update to a building's maintenance notice. The
primary acknowledges the write. The reader then switches to a replica
that has yet to copy it. Returning the old notice to the author breaks
the read-your-writes guarantee. Another resident who did not write the
update has a different requirement.

## Compare the policies in the browser

1. {workbench}`Open Session reads after failover <session-reads>`.
   The model opens on `Immediate` and `ReadsOwnWrite`. Choose **Run check**.
   Which action lets the author see the old notice?
2. Expand **Compare two scenarios**, choose **Behavior** and `SessionOnly`, then choose
   **Compare scenarios**. Find the first blocked call and the separate
   `SessionOnly` verdict. Use **Replay baseline trace** to verify the
   stale read under `Immediate`.
3. Select `SessionOnly` and run `VisitorReadsOld`. Repeat under
   `Global`. Which policy still answers the unrelated visitor with the
   old notice?
4. Predict what happens if the copy remains available forever. Run
   `AuthorGetsReply` under `CopyPossible` and `CopyScheduled` to check.

## Read the results and run the native checks

For offline use, {download}`download the session reads model <session_reads.model>`.
From a checkout, run all 17 declared checks with the native CLI.

For the commands below, [use the CLI from your checkout](getting-started.md#session-cli).

```sh
model=examples/session-reads/session_reads.model
model-workbench check "$model" --all
```

| Policy or assumption | Author always sees the write when a reply arrives | Every requested author read eventually gets a reply | An unrelated visitor can read the old notice |
| --- | --- | --- | --- |
| `Immediate` | Violated | Holds | Witness found |
| `SessionOnly` | Holds | Violated | Witness found |
| `Global` | Holds | Violated | Unreachable |
| `CopyPossible` | Holds | Violated | Witness found |
| `CopyScheduled` | Holds | Holds | Witness found |

The model has one acknowledged write, one switch to the replica and at
most one read per resident. All reads in the exercise start after the
switch. Every scenario assumes weak fairness for answering the author
when the answer remains available. Only `CopyScheduled` also assumes
weak fairness for copying the write.

## Follow the failing read through the repair

Save and replay the stale read, then compare the same call sequence in
the session-scoped policy. Both `ReadsOwnWrite` in `Immediate` and
`AuthorGetsReply` in `CopyPossible` declare `expect violation`. Finding
the violation exits 0 because the model predicted it. An exit of 1
means the result disagrees with the expectation.

```sh
evidence=$(mktemp -d)
model-workbench check "$model" --scenario Immediate --property ReadsOwnWrite \
  --trace "$evidence/stale-read.json"
model-workbench replay "$model" "$evidence/stale-read.json"
model-workbench contrast "$model" --mode behavior --property ReadsOwnWrite \
  --baseline Immediate --alternative SessionOnly \
  --baseline-trace "$evidence/stale-read.json"
```

The shortest failure publishes the notice, switches to the replica,
requests the author's read and returns the old version. The repaired
policy blocks that last step. It can still answer the unrelated
visitor. The global policy also withholds the old notice from the
visitor. The visitor reachability check covers the old reply. It gives
no guarantee that the visitor eventually receives a reply.

Next compare the two scenarios where copying is possible.

```sh
model-workbench check "$model" --scenario CopyPossible --property AuthorReadsNew
model-workbench check "$model" --scenario CopyPossible --property AuthorGetsReply
model-workbench check "$model" --scenario CopyScheduled --property AuthorGetsReply
```

`AuthorReadsNew` finds one execution that copies the notice and delivers
it. `AuthorGetsReply` also asks about executions where copying remains
available forever. In `CopyPossible`, the author can wait indefinitely.
In `CopyScheduled`, the additional assumption rules out that loop.
The guarantee concerns a requested read and sets no real-time deadline.

This original exercise applies the read-your-writes discussion in
[Designing Data-Intensive Applications, 2nd Edition, chapter 6](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/ch06.html).
The modeled claim applies to this one-write scope and the stated
scheduling assumptions.

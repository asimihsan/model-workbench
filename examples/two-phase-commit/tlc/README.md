# Two-Phase Commit oracle

This comparison uses the same two policies as the Workbench example.
Under the safe policy a prepared participant waits for the coordinator.
Allowing that participant to abort on a timeout can leave it disagreeing
with one that committed.

TLC and a Python reference independently enumerate both graphs for two,
three, and four managers. The comparison normalizes the TLA+ abort
actions to the single Workbench abort action and preserves named
self-loops. It compares all TLC and Python state and edge sets. It also
checks the native Workbench graph counts and verifies the grounded TLC
and Workbench witness edges against the independent relation. Successful
commit and timeout failure witnesses are checked separately. Workbench
strictly replays its saved witnesses as part of the run.

The unchanged upstream modules come from TLA+ Examples revision
`59fd4c8af32d7e4d6787a5547a8955a0e0aa893e`. See the
[upstream license notice](../notices/TLA-Examples-MIT.md) and the
[source module directory](https://github.com/tlaplus/Examples/tree/59fd4c8af32d7e4d6787a5547a8955a0e0aa893e/specifications/transaction_commit).

Forgejo runs the comparison with the checkout's native CLI and the
[TLC 1.8.0 JAR](https://github.com/tlaplus/tlaplus/releases/tag/v1.8.0).
The runner verifies the JAR digest before starting Java. It retains
the checked outputs and the source and tool identities in the
`two-phase-tlc` artifact.

## Run locally

From the repository root, use Java 25 and Python 3.15. Set `TLC_JAR`
to the downloaded release JAR and `WORKBENCH` to the path of a native
CLI built with `MODEL_WORKBENCH_REVISION` set to `REVISION`. Select a
new directory for `OUTPUT`.

```sh
oracle=examples/two-phase-commit/tlc
bash "$oracle/run-tlc.sh" "$TLC_JAR" "$OUTPUT"
python -B "$oracle/compare.py" "$OUTPUT" "$WORKBENCH" "$REVISION"
python -B "$oracle/check_negative_controls.py" "$OUTPUT"
```

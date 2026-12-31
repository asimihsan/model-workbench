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
[TLC build from revision 52a6ba2](https://github.com/tlaplus/tlaplus/tree/52a6ba2d8259ab43c365cc525d4f36e4da2986c9).
The runner verifies the JAR digest before starting Java. It retains
the checked outputs and the source and tool identities in the
`two-phase-tlc` artifact.

## Run locally

The original release asset changed in place. CI retains the original build
on an independent tool branch. Public checkouts need a copy with SHA-256
`660e7b331afbf57249801377f8352d12d953c838bf94e1dedd6b4c42bc6766c8`.
Pass its absolute path in `WORKBENCH_TLC_JAR` for `mise run oracle:tlc`.
A different build requires a fresh comparison before changing the pins.

From the repository root, use Java 25 and Python 3.15. Set `TLC_JAR`
to the retained JAR and `WORKBENCH` to the path of a native
CLI built with `MODEL_WORKBENCH_REVISION` set to `REVISION`. Select a
new directory for `OUTPUT`.

```sh
oracle=examples/two-phase-commit/tlc
bash "$oracle/run-tlc.sh" "$TLC_JAR" "$OUTPUT"
python -B "$oracle/compare.py" "$OUTPUT" "$WORKBENCH" "$REVISION"
python -B "$oracle/check_negative_controls.py" "$OUTPUT"
```

# Can an upgrade undo a rollback?

A device runs V1. An operator releases V2, making a new version available,
and sends an instruction to install it. After finding a bug, the operator
sends a rollback to return to V1. Predict which version should run once
both instructions arrive.

## Replay the failure

Open the example in the Workbench below. Select `reorderable` and
`ConvergedWhenQuiescent`, then run the check. In the witness, the device
receives the rollback first. The delayed upgrade then leaves the device on
V2. Use **Replay trace** to verify the recorded sequence.

## Check what ordered delivery fixes

Use the [CLI contrast guide](../how-to.md#rollback-policy-contrast)
to follow those same calls under first-in, first-out delivery. The third
call tries to deliver the rollback while the upgrade is still at the front
of the queue. This call is blocked. A separate check explores all six
reachable FIFO states and finds that whenever both messages arrive, the
device ends up on V1.

Both messages can arrive, and the model also permits waiting forever.
The guarantee applies once both instructions arrive on this device.

## Check that delivery actually happens

The model calls the device quiescent after the operator sends both
instructions and the queue empties. Its invariant then requires the
running release to match the operator's intent. If a bug prevents delivery,
the invariant still holds because the queue never empties after publication.

Run the branch probe from the repository root with the native CLI.

```sh
model-workbench quality examples/rollback/rollback.model \
  examples/rollback/branch-coverage.json
```

The probe selects the implication in `ConvergedWhenQuiescent` under
`fifo`. It requires the invariant to hold and the condition
`Quiescent` to evaluate both false and true. Read the
[branch probe reference](../reference.md#branch-coverage-probes) to
interpret a missing arm or an incomplete search.

```{workbench-examples} rollback
```

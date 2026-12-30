# Can a late upgrade undo a rollback?

A device runs V1. You send an instruction to install V2, discover a bug,
and send a second instruction to go back to V1. Once both instructions
are delivered, should the device be running V1?

The [complete model](rollback.model) records the intended
and running versions separately. This excerpt shows the delivery action and
the guarantee we want to check.

```text
action deliver(id: MessageId) when
  queueCanTake(pending, id, order == Fifo)
{
  pending := removeFirst(pending, id)
  running := put(running, payload(id).to, payload(id).release)
}

predicate Quiescent =
  published == {Upgrade, RollbackCommand} and pending == []

invariant ConvergedWhenQuiescent =
  Quiescent implies running == intent
```

An `action` can run when its guard holds. The invariant says the device's
running version should match the requested version once both commands have
been sent and the queue is empty.
A `scenario` supplies the concrete devices and delivery rules. Inheritance
lets the second scenario vary only the ordering assumption.

```text
scenario fifo {
  scope Device = {bus}
  bind target = bus
  bind order = Fifo
}

scenario reorderable extends fifo {
  bind order = Reorderable
}

check ConvergedWhenQuiescent in fifo
check ConvergedWhenQuiescent in reorderable
```

## Check the original failure

Clone this repository and install [Rustup](https://rustup.rs/). Run the
following from the checkout. Cargo selects the pinned toolchain.

```sh
cargo build --locked --release -p model-workbench-cli

cli=target/release/model-workbench
model=examples/rollback/rollback.model

"$cli" check "$model" --scenario fifo \
  --property ConvergedWhenQuiescent
"$cli" check "$model" --scenario reorderable \
  --property ConvergedWhenQuiescent --trace rollback.trace.json
```

The FIFO check reports `verdict=holds` across six states. The reorderable
check reports `verdict=violation` and exits with status 1. Its four-step
witness ends with the operator expecting V1 while the device runs V2. The
rollback arrives first, allowing the delayed upgrade to undo it.

![At the final witness step, Upgrade arrives late. The intended version is V1 and the running version is V2.](../../docs/images/rollback-witness.png)

Replay the saved witness against the same model.

```sh
"$cli" replay "$model" rollback.trace.json
```

Use a fresh trace path if you repeat the check.

## Export a sequence diagram

Add `--mermaid` to the reorderable check to write its witness as a Mermaid
sequence diagram. This check still exits with status 1.

```sh
"$cli" check "$model" --scenario reorderable \
  --property ConvergedWhenQuiescent \
  --mermaid rollback.mmd \
  --lane publish=Operator:Channel \
  --lane deliver=Channel:Device
```

Read the arrows from top to bottom. In steps 1 and 2 the operator sends
the upgrade to V2, then the rollback to V1. In steps 3 and 4 the channel
delivers the rollback first and the upgrade last. The shaded step marks
the violation. The queue is empty and the device runs V2, although the
operator requested V1.

![The operator sends the upgrade first, but the device receives it last. The highlighted final step shows the empty queue and the device running V2.](../../docs/images/rollback-sequence.png)

[View the Mermaid source](../../docs/images/rollback-sequence.mmd).

The `--lane` flags give each action a sender and receiver in the diagram.
Use a fresh diagram path each time you export.

## Try the fix on the same execution

From the checkout root, use a new trace directory and the baseline trace
from the earlier check.

```sh
traces=$(mktemp -d)
"$cli" contrast "$model" --mode behavior \
  --property ConvergedWhenQuiescent --baseline reorderable --alternative fifo \
  --baseline-trace rollback.trace.json --trace-dir "$traces"
"$cli" check "$model" --scenario fifo --property Quiescent
```

Under FIFO, call 3, `deliver(RollbackCommand)`, is blocked at state 2
because the upgrade is at the front of the queue. That explains where
the recorded sequence stops. The independent FIFO search also reports
`holds` across all six reachable states. The `Quiescent` query reports
`found`, showing that both commands can arrive. Delivery can still stall
forever. The invariant applies after both commands have arrived.

See the [project README](../../README.md#open-the-local-browser-preview)
for the local browser preview.

## Measure the interactive lesson

Use an unpacked, trusted site artifact with its original manifests.
Verify its archive digest and full revision against the build receipt
before running the benchmark. Use the repository's Playwright installation
and both browser engines. From a clean checkout at the packaged revision,
with the unpacked files in `target/site`, run

```sh
mise run bench:rollback -- target/site "$(git rev-parse HEAD)" target/rollback-times.json
```

Choose a new output file for each run. The task checks the site inventory,
engine revision and engine hashes. Each browser opens 30 fresh pages.
After navigation each page runs the original check, replays its witness,
tests that witness against FIFO and checks FIFO independently.

Each row records milliseconds from a scripted click to worker events,
the result text update (`dom`) and the second animation frame (`frame`).
For the nearest-rank p95, sort the 30 measurements for one browser and
step and take the 29th. The first check includes worker startup.
The worker can acknowledge a request before WebAssembly is ready.
These timings do not isolate engine preparation or measure actual paint.

A separate run samples WebAssembly linear memory at startup and after
each result. This excludes browser and JavaScript memory. A one-unit
control must leave the first question unresolved. Memory and cutoff
controls are outside the timed trials.

### Compare the workspace and guided instructions

On the same host, verify two site archives against their publication
receipts and unpack them into separate directories. Use their full
revisions and a new results file.

```sh
mise run bench:rollback-workspace -- BASE_SITE BASE_SHA CANDIDATE_SITE CANDIDATE_SHA target/workspace-times.json
```

The benchmark rotates the baseline guide, candidate guide, and candidate
workspace in each round. It runs 30 fresh pages per arm in Chromium and
WebKit. All arms verify the same saved witness and the same work counts.
The workspace opens the local model and reads its declarations first.
Its first check is warm. Compare the full journey measurements to
include that setup. The journey ends at the second frame of the last
result and includes the scripted interactions between results.

The receipt records individual worker event, DOM, and frame timestamps.
A separate page per arm samples WebAssembly linear-memory capacity at
startup and after each result. It does not measure browser RSS.

For local investigation, pass an optional final JSON overlay receipt
with `candidate`, `retained_engine_revision`,
`rebuilt_modules` hashes for the three Rollback JavaScript modules, and
the `rebuilt_rollback_html` hash. The candidate directory must retain
the baseline manifest and every file outside `docs/`. The benchmark
records the effective file hashes and labels this run as a docs overlay.
Use packaged-site trials for release qualification.

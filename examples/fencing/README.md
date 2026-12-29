# Lease fencing

To check the order of events, run `GrantBlocksFirstOldWrite` in `Safe`.
This deliberately overstrong claim fails. Bob already has the lease
when the first application changes `applied` from `Zero` to `One`.
The state predicate `GrantAloneIsNotFence` alone cannot establish that
order. An earlier application can leave the same value behind.

This bounded model follows *Designing Data-Intensive Applications*, chapter 9, “Fencing off zombies and delayed requests.” The resource acknowledges Bob's new fencing token in `fence()`. After that action, Alice's older writes must be rejected. A new lease grant alone does not yet establish that guarantee.

There are two clients, two issued epochs plus an initial sentinel, at most one outstanding write per client, explicit expiry and pause/resume, and at most one resource restart. Epochs never wrap. `acknowledged` and the stale-write observer retain history across every restart policy.

```sh
target/debug/model-workbench check examples/fencing/fencing.model --scenario Safe --property NoStaleWrites
target/debug/model-workbench check examples/fencing/fencing.model --scenario Safe --property NewOwnerWrote
target/debug/model-workbench check examples/fencing/fencing.model --scenario Safe --property GrantAloneIsNotFence
target/debug/model-workbench check examples/fencing/fencing.model --scenario Safe --property GrantBlocksFirstOldWrite
target/debug/model-workbench check examples/fencing/fencing.model --scenario LeaseOnly --property NoStaleWrites --trace /tmp/lease-only.trace.json
target/debug/model-workbench replay examples/fencing/fencing.model /tmp/lease-only.trace.json
target/debug/model-workbench check examples/fencing/fencing.model --scenario VolatileFence --property NoStaleWrites
```

`NoStaleWrites` holds in `Safe`, which also admits useful new-owner writes. It also admits an old-owner write after Bob's lease grant but before the resource's fence acknowledgement. `LeaseOnly` fails in five actions: expire, grant, publish Alice's write, acknowledge Bob's fence, deliver Alice's write. `VolatileFence` inserts a resource restart after the fence and fails in six actions because the stored token was volatile. The observer does not reset, so the lost resource fence cannot hide the violation.

The independent direct-state oracle exhausts 128/176/200 states and 512/716/774 named edges for the three policies, respectively. It compares these totals against full checker runs and independently validates shortest witness steps and replay. This finite safety result does not establish an eventual-delivery guarantee or support renewal/counter wraparound.

## Acknowledge a fence before it is durable

[`fence_ack.model`](fence_ack.model) separates the fence write into three
steps. The resource stages Bob's token in memory, persists it to storage,
and acknowledges it. The `Early` policy can acknowledge after staging.
A restart clears the staged token, so a delayed write from Alice can
still reach storage after the acknowledgment.

```sh
trace=$(mktemp -d)/early-fence.json
model=examples/fencing/fence_ack.model
cli=target/debug/model-workbench
"$cli" check "$model" --scenario Early --property NoStaleWrites --trace "$trace"
"$cli" replay "$model" "$trace"
"$cli" contrast "$model" --mode behavior --property NoStaleWrites \
  --baseline Early --alternative Durable --baseline-trace "$trace"
```

The first check finds the declared violation and exits successfully. The contrast
blocks the early acknowledgment under `Durable` and independently checks
the repaired policy. `AtomicWrite` also holds in the same finite scope.

`FenceBeforeAnyWrite` asks whether the resource can durably install and
acknowledge the fence before it applies any write. Bob's write can install
the token itself, so observing a successful new-owner write alone would
miss a broken persistence step. Disabling `persistFence` makes the
dedicated control unreachable while `NewOwnerWrote` still succeeds.

## Exercise the paused worker in a Rust simulation

Run the conformance tests and save the corresponding model paths and
observed receipts.

```sh
mise run conformance:fencing
cargo run --quiet --locked -p model-workbench --features model-session-study \
  --example fence_controlled > fencing-receipts.json
```

The simulator advances a virtual clock to just before expiry and then to
the exact deadline. A restart replaces the device's staged state while
preserving the simulated disk. The test campaign orders the worker's
resume, publish, and delivery around the fence acknowledgement,
persistence, and restart boundaries. It checks the receipt history
against an independent acceptance rule and replays every model path.

The faulty schedule first accepts one write from Alice, then accepts a
second write carrying the same token after the fence acknowledgement.
The stored application state can have the same value after both writes.
The separate acceptance receipt makes the stale write observable. The
atomic variant also permits legitimate writes before acknowledgement.
The simulation covers one delayed worker, one restart, and the listed
boundaries. Its disk models persistence across restarts in memory.

### Target the acknowledgement and restart windows

Compare seeded schedule selection with selection that prioritizes
windows the current trial has yet to exercise.

```sh
cargo run --quiet --locked -p model-workbench --features model-session-study \
  --example fence_controlled -- --guidance > fencing-guidance.json
```

Both campaigns select four distinct legal schedules per policy and seed,
with identical command and model work limits. Selection uses caller
commands, so it cannot see which writes the implementation accepts.
The report records which windows each trial covered, including whether
the durable fence preceded or followed restart. It retains the first
stale write's receipts and replay-checked model path. These comparisons
apply to the schedules exercised by the simulation.

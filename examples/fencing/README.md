# Lease fencing

This bounded model follows *Designing Data-Intensive Applications*, chapter 9, “Fencing off zombies and delayed requests.” The resource acknowledges Bob's new fencing token in `fence()`. After that action, Alice's older writes must be rejected. A new lease grant alone does not yet establish that guarantee.

There are two clients, two issued epochs plus an initial sentinel, at most one outstanding write per client, explicit expiry and pause/resume, and at most one resource restart. Epochs never wrap. `acknowledged` and the stale-write observer retain history across every restart policy.

```sh
target/debug/model-workbench check examples/fencing/fencing.model --scenario Safe --property NoStaleWrites
target/debug/model-workbench check examples/fencing/fencing.model --scenario Safe --property NewOwnerWrote
target/debug/model-workbench check examples/fencing/fencing.model --scenario Safe --property GrantAloneIsNotFence
target/debug/model-workbench check examples/fencing/fencing.model --scenario LeaseOnly --property NoStaleWrites --trace /tmp/lease-only.trace.json
target/debug/model-workbench replay examples/fencing/fencing.model /tmp/lease-only.trace.json
target/debug/model-workbench check examples/fencing/fencing.model --scenario VolatileFence --property NoStaleWrites
```

`Safe` holds and admits useful new-owner writes. It also admits an old-owner write after Bob's lease grant but before the resource's fence acknowledgement. `LeaseOnly` fails in five actions: expire, grant, publish Alice's write, acknowledge Bob's fence, deliver Alice's write. `VolatileFence` inserts a resource restart after the fence and fails in six actions because the stored token was volatile. The observer does not reset, so the lost resource fence cannot hide the violation.

The independent direct-state oracle exhausts 128/176/200 states and 512/716/774 named edges for the three policies, respectively. It compares these totals against full checker runs and independently validates shortest witness steps and replay. This finite safety result does not establish an eventual-delivery guarantee or support renewal/counter wraparound.

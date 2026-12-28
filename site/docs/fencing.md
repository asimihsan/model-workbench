# Fence stale writers after lease expiry

A lease can expire while its holder is paused. The old process may later resume and act on an obsolete belief that it still owns the resource. Even if the process stops issuing new requests, a write it sent earlier can remain delayed in the network. Reassigning the lease does not remove that request.

The question is therefore about what the **resource accepts**, not only who the lease service considers the current owner. A fencing token gives each owner an ordered epoch. Once the resource acknowledges a newer fence, it must reject requests carrying older epochs. The model isolates this boundary and includes two deliberately broken controls.

The argument is motivated by [*Designing Data-Intensive Applications*](https://dataintensive.net/), particularly “Process Pauses,” “Distributed Locks and Leases,” and “Fencing off zombies and delayed requests.” The executable model is a small resource-side abstraction. It is not a transcription of a complete lease service.

## The obligation starts at acknowledgement

Alice holds epoch `One`; Bob receives epoch `Two` after Alice's lease expires. It is tempting to write a property saying Alice can never affect storage after Bob receives a lease. That would claim too much: the resource may not yet know about Bob's epoch.

The action `fence()` represents an atomic resource-side fence write **and its acknowledgement**. From that event onward, accepting an older write is a safety violation. Before it, an old write is permitted by this model. `GrantAloneIsNotFence` deliberately finds such an execution. This positive example explains the boundary instead of leaving the reader to infer it from a holding result.

```{image} _static/fencing-execution.svg
:alt: Illustrative delayed-write sequence distinguishing lease expiry and new grant from the resource's fence acknowledgement.
```

This sequence is illustrative. The checker may select a different legal ordering. Use a saved witness to inspect the concrete execution returned for your selected policy.

## What each variable represents

The lease stage is `Old`, `Expired` or `New`. Expiry is an explicit event, not an arithmetic comparison with a clock. Alice can pause and resume. She may keep publishing with her old epoch after expiry, capturing the failure of relying on her local belief.

`pending` is a set containing at most one identified write per client. Publication and delivery are separate actions, so expiry, a new grant or a restart can occur between them. This is the mechanism that makes delayed requests observable.

`stored` is the resource's remembered fence. `applied` records the epoch of the last accepted write. These summarize storage behavior without modeling a payload or an actual filesystem.

Two independent observers make the safety property meaningful. `acknowledged` retains the newer fence the resource has already promised to enforce. `stale` records whether any accepted write was older than that acknowledged fence. Both survive restart under every policy. A broken resource cannot erase its obligation by forgetting its own fence, and a later good write cannot erase an earlier violation.

## Three policies, one question

**Safe** checks each incoming token and persists the resource fence through restart. **LeaseOnly** accepts every delayed write, so the resource never enforces epochs. **VolatileFence** checks tokens while the fence is present but clears `stored` during restart.

All three policies face the same observer property, `NoStaleWrites`. Keeping the environment and obligation fixed makes the controls informative. The broken policies do not fail because they were asked a stronger question; they fail because their acceptance rules cannot maintain the same acknowledged promise.

The model has two clients, two issued epochs plus the `Zero` sentinel, at most two outstanding writes and at most one resource restart. Epochs never wrap. These bounds make complete exploration and an independent direct-state oracle practical.

## Run safety, positive examples and broken controls

```{workbench-tutorial} fencing
```

These commands come from the executable tutorial cases. Commands finding the intended broken-control violations exit with status **1**. That exit is part of the example's expected semantic result, and the documentation gate checks it explicitly. Replay then validates the saved evidence rather than searching for a new execution.

In the browser, select **Lease fencing**, choose the policy scenario, and keep `NoStaleWrites` as the property. Compare the result with `NewOwnerWrote`: the latter establishes that a useful new-owner write can occur under the safe rule. A safety property that held only because no writes could ever happen would be much less convincing.

`Defined` is intentionally true and exists for exhaustive graph measurement and independent oracle comparison. It is not a substitute for `NoStaleWrites`; its holding result makes no meaningful stale-writer guarantee.

## Explain the failures action by action

A shortest lease-only failure takes five actions: expire Alice's lease, grant Bob's lease, publish Alice's old write, acknowledge Bob's fence, then deliver Alice's write. The publication may precede acknowledgement; the safety failure occurs at **delivery**, when the resource accepts an epoch older than its promise.

A shortest volatile-fence failure takes six actions. It places a resource restart after acknowledgement and before the delayed old write is delivered. Restart clears the resource fence, so token checking alone now accepts a request that the persistent observer still identifies as stale.

Step through the witness in the workbench. Compare `stored`, `acknowledged`, `applied` and `stale` before and after restart and delivery. Their different roles are the explanation: persistence of the resource's enforcement state matters even when the token ordering rule itself is correct.

## What completed exploration establishes

The independent direct-state oracle exhausts **128 states and 512 named edges** for Safe, **176 and 716** for LeaseOnly, and **200 and 774** for VolatileFence. Tests compare these totals with checker runs and independently validate shortest witness transitions and replay endpoints. These measurements give evidence that the bounded implementation matches the intended transition model; graph counts alone would not establish the property.

Safe holds for this finite model. That conclusion does not prove an unbounded production storage protocol. The abstraction omits lease renewals, token wraparound, multiple restarts, ordering between writes carrying the same epoch and separate storage/acknowledgement failure windows. It makes no eventual-delivery claim and assumes neither accurate client clocks nor bounded network delay.

A cutoff is inconclusive, even for a model whose smaller oracle case passed. Replay validates the selected saved execution, not all possible schedules. For a next iteration, choose a concrete missing failure boundary, represent it as additional state and actions, and identify the observer history that must survive it.

## What if storage acknowledges before persistence?

In the split-fence example, storage stages Bob's fence in memory before
persisting it. If storage acknowledges the staged fence and then restarts,
it can forget the fence and accept Alice's delayed write. The shortest
failure takes seven actions.

Waiting for persistence blocks the early acknowledgment in the saved
trace. A separate check verifies the repaired policy in the same finite
scope. A reachability check asks whether storage can acknowledge the
fence before applying any write. That check catches disabled persistence
even when Bob can still write successfully.

[Run the split-fence comparison](https://github.com/asimihsan/model-workbench/tree/main/examples/fencing#acknowledge-a-fence-before-it-is-durable).

## Read the annotated source

Teaching comments in this display explain the purpose of declarations. Run the canonical source from the workbench or repository.

```{workbench-annotated} fencing
```

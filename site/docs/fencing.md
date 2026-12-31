# Fence stale writers after lease expiry

Alice sends a write and pauses. Her lease expires. Bob receives a new
lease while Alice’s request is still in the network. If the request
arrives now, must storage reject it?

(investigate-the-handoff)=
## When does protection begin?

Predict what storage will do when Alice’s old write arrives. Does Bob need
a new lease, a promise from storage, or a promise that survives a restart?
Alice has token One and Bob has Two. Zero means no token yet.

Run the checks here. Compare the last two states. The first violation challenges
a deliberately stronger claim about the grant. Then select **What if
storage restarts?** to find an actual stale write. The model allows one
restart and one pending write per client. The checker may find an
execution where Alice sends her request **after** expiry.

```{raw} html
<section id="fence-lab" aria-label="Test the storage policy" hidden>
  <div class="fence-controls">
    <button type="button" id="fence-run">Run six checks and replay the traces</button>
    <button type="button" id="fence-stop" hidden>Cancel</button>
    <span role="status"></span>
  </div>
  <div class="fence-grid" hidden>
    <div role="group" aria-label="Choose a question"></div>
    <div id="fence-detail" tabindex="-1" role="region" aria-label="Selected result"></div>
  </div>
</section>
```

## Investigate the handoff in the full workbench

1. {workbench}`Open the browser workbench <fencing#handoff-guide>` with **Lease fencing** loaded.
   The **Lease guide** opens at **Read a snapshot**. Select **Lease guide** to return to the questions.
   Each numbered button sets the scenario and property. **Run this check** starts the search.
   Select `Safe` and run `GrantAloneIsNotFence`. You can find a state
   with Bob’s new lease and Alice’s value. Could Alice have written
   **before** the grant and left that value behind?
2. Stay in `Safe` and run `GrantBlocksFirstOldWrite`. Look at states
   `3` and `4`. Expand **Full state** for each. Who holds the lease just
   before delivery? What changes
   in `applied`? Replay the violation.
3. Run `NoStaleWrites` in `Safe`. Which event starts this guarantee?
   Predict the result if the resource forgets the fence on restart.
   Switch to `VolatileFence`, run the same check and replay the failure.

```{raw} html
<details><summary>Explain how the safe policy can fail the second check</summary>
<p>The state predicate in the first check leaves the order of events open.
The second check tests a transition. Before delivery, Bob has the lease,
the acknowledged fence is Zero and no write has taken effect. The next
state records Alice’s epoch One. This proves the resource can accept her
write after the grant. Publication itself could happen on either side
of the grant.</p>
<p>The durable policy promises protection from acknowledgement onward.
A restart under VolatileFence erases the stored fence. The observer
remembers the promise, so it still detects a subsequent stale write.</p>
</details>
```

### From a fencing token to a storage promise

> Let’s assume that every time the lock service grants a lock or lease, it
> also returns a *fencing token*, which is a number that increases every
> time a lock is granted (e.g., incremented by the lock service). We can
> then require that every time a client sends a write request to the storage
> service, it must include its current fencing token.

```{image} figures/ddia_0906.png
:width: 100%
:alt: Client 1 pauses with token 33. Client 2 acquires token 34 and writes. Storage rejects client 1’s later write with token 33.
```

**Figure 9-6.** Martin Kleppmann and Chris Riccomini,
[*Designing Data-Intensive Applications*, second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/),
O’Reilly, 2026, chapter 9, “Fencing off zombies and delayed requests.”
Excerpt and figure © 2026 Martin Kleppmann and Chris Riccomini. All rights reserved.

Select the figure to open it at full size.

In the figure, storage has already accepted token 34 when token 33 arrives.
Choose **What if storage restarts?** In that replay Alice and Bob have
tokens One and Two. Find the first
step where storage learns about Two. Is it the step where Bob gets the lease?

The model adds a separate event, `fence()`, so we can ask exactly when storage
has promised to reject older tokens. The restart experiment tests
whether that promise survives a crash.

If storage accepted a token but crashed before replying, which part
of this model would you have to split to investigate that case?

## The obligation starts at acknowledgement

Alice holds epoch `One`. Bob receives epoch `Two` after Alice's lease
expires. The resource may still be unaware of Bob's epoch.

The action `fence()` represents an atomic resource-side fence write **and its acknowledgement**. From that event onward, accepting an older write is a safety violation. Before it, an old write is permitted by this model. The prime in `applied' != One` refers to the value after the action.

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

(run-safety-positive-examples-and-broken-controls)=
## Repeat the six checks in a terminal

[Build the CLI](getting-started.md#native-command-line) and run these
commands from the repository root in Fish. The [interactive checks](#when-does-protection-begin)
use the same model and replay every witness, including the end-state example.

```{workbench-tutorial} fencing
```

These commands come from the executable tutorial cases. Commands finding the intended broken-control violations exit with status **1**. That exit is part of the example's expected semantic result, and the documentation gate checks it explicitly. Replay then validates the saved evidence rather than searching for a new execution.

Compare `NoStaleWrites` with `NewOwnerWrote` in the safe design. The latter establishes that a useful new-owner write can occur under the safe rule. Find `deliver(Bob)` in the replay. What does `acknowledged` say just before delivery?
The final state shows both a write and an acknowledgement. It leaves their order open.
To show a write after acknowledgement, find a `deliver(Bob)` step where
`acknowledged` is already `Two` and `accepts(Bob)` is true before delivery.
A repeated write can leave `applied` unchanged.

`Defined` is intentionally true and exists for exhaustive graph measurement and independent oracle comparison. It is not a substitute for `NoStaleWrites`; its holding result makes no meaningful stale-writer guarantee.

## Explain the failures action by action

A shortest lease-only failure takes five actions: expire Alice's lease, grant Bob's lease, publish Alice's old write, acknowledge Bob's fence, then deliver Alice's write. The publication may precede acknowledgement; the safety failure occurs at **delivery**, when the resource accepts an epoch older than its promise.

A shortest volatile-fence failure takes six actions. It places a resource restart after acknowledgement and before the delayed old write is delivered. Restart clears the resource fence, so token checking alone now accepts a request that the persistent observer still identifies as stale.

In the workbench, check `NoStaleWrites` in `VolatileFence`.
Choose **Verify by replay** to validate the recorded steps. Enter `5`
in **State** and leave the field to jump to `restart()`, or use **Next**
to follow each step. Which value did the resource forget?

1. Find `stored` under **Changed values**. It went from `Two` to `Zero`.
   Open **Full state** to confirm that `acknowledged` still reads `Two`.
2. Choose **Show assignment to stored**. Read the policy condition,
   then return to the same step. The resource has lost the information
   it needs to enforce its promise.
3. Open **Compare two scenarios**, choose `Safe` and select `stored`.
   Choose **Compare scenarios**, then **View comparison** beside it.
   Select **First difference** in the results. Both
   resources ran `restart()`. Why does one still reject Alice’s write?
4. Choose **Inspect assignment to stored**. The baseline resets the
   fence to `Zero`. Under `Safe`, the same assignment keeps `Two`.
   Choose **Back to comparison state 5** and check both values in
   the table. The policies disagree before Alice’s write arrives.
5. Choose **Back to original witness** and advance to `deliver(Alice)`.
   Check `applied` and `stale`.
   The delayed write passes the check against `Zero` even though the
   resource already acknowledged `Two`.

## What completed exploration establishes

The independent direct-state oracle exhausts **128 states and 512 named edges** for Safe, **176 and 716** for LeaseOnly, and **200 and 774** for VolatileFence. Tests compare these totals with checker runs and independently validate shortest witness transitions and replay endpoints. These measurements give evidence that the bounded implementation matches the intended transition model; graph counts alone would not establish the property.

`NoStaleWrites` holds in `Safe` for this finite model. That conclusion does not prove an unbounded production storage protocol. The abstraction omits lease renewals, token wraparound, multiple restarts, ordering between writes carrying the same epoch and separate storage/acknowledgement failure windows. It makes no eventual-delivery claim and assumes neither accurate client clocks nor bounded network delay.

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

[Read the split-fence CLI instructions on GitHub (main)](https://github.com/asimihsan/model-workbench/tree/main/examples/fencing#acknowledge-a-fence-before-it-is-durable).

## Read the annotated source

Teaching comments in this display explain the purpose of declarations. Run the canonical source from the workbench or repository.

```{workbench-annotated} fencing
```

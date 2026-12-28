# Design review of order delivery and retries

A shop accepts an order and must eventually deliver it. If delivery
fails, the shop can queue the order for retry. Suppose the retry worker
can run whenever the order is queued. Is that enough to guarantee
delivery? What if the shop can also forget the order?

## Finding

A queued order can wait forever under `BestEffort`. Adding weak
fairness for `retry(parcel)` excludes that execution. Weak fairness
requires a continuously enabled action to run eventually. In the queued
state, retry stays enabled until it delivers the parcel.

The `ScheduledRetry` policy still permits a different failure. An
attempt can forget the order, leaving nothing for the retry worker to
do. `NeverForget` removes that outcome and keeps the scheduling
assumption. The full bounded check holds under that policy.

| Policy | The saved queued execution | Independent verdict |
| --- | --- | --- |
| BestEffort | Strict replay validates the failure | Violation |
| ScheduledRetry | Weak fairness excludes the loop | Violation. A separate failure forgets the parcel. |
| NeverForget | Separate check with a changed binding | Holds |

The comparison covers one order, `parcel`. Every policy assumes weak
fairness for `attempt(parcel)`. The last two also assume weak fairness
for `retry(parcel)`. `BestEffort` and `ScheduledRetry` both bind
`mayForget = true` and allow the same transitions. `NeverForget` binds
`mayForget = false` and removes the forget outcome.

## Reproduce the queued failure

Build the CLI with the [getting started instructions](getting-started.md)
and run these commands from the repository root. The example checks
`BestEffort` and then uses the native continuation API to choose the
transition that queues the accepted parcel. It strictly replays the
resulting execution before saving it.

```sh
cli="${CARGO_TARGET_DIR:-target}/release/model-workbench"
model=examples/delivery-policy/order_delivery.model
evidence=$(mktemp -d)
git rev-parse HEAD > "$evidence/revision.txt"
cargo run --locked --quiet -p model-workbench --example order_retry_trace \
  > "$evidence/queued.trace.json"
"$cli" replay "$model" "$evidence/queued.trace.json" \
  --mermaid "$evidence/queued.mmd"
```

The diagram shows the prefix `accept(parcel)`, then `attempt(parcel)`
with destination `RetryQueued`. The parcel is still owed. The remaining
execution waits in that state forever. The diagram shows one replayed
witness for the selected branch, with no shortestness guarantee.

## Check what changes under fairness

```sh
"$cli" contrast "$model" --mode fairness --property DeliveredAfterAcceptance \
  --baseline BestEffort --alternative ScheduledRetry \
  --baseline-trace "$evidence/queued.trace.json" \
  --trace-dir "$evidence/scheduled"
"$cli" replay "$model" "$evidence/scheduled/02-alternative.trace.json"
"$cli" check "$model" --scenario NeverForget --property DeliveredAfterAcceptance
```

The contrast checks whether the saved loop satisfies the added fairness
obligation. Retry is enabled throughout that loop, and it occurs zero
times. In the independently checked alternative, the replayed failure
takes the `Forgotten` outcome. The separate `NeverForget` check evaluates
the changed transition system.

The [browser walkthrough](models/order-delivery.md) also checks the
queued branch directly. After the selected attempt under
`ScheduledRetry`, every fair continuation satisfies the pending delivery
obligation for this parcel. That branch result and the whole-model
violation can both hold. If a check reaches a resource limit, retain the
cutoff as an unresolved result.

The [delivery policy tutorial](delivery-policy-tutorial.md) supplies a
second comparison. Two policies exclude the same saved execution.
One holds on its own check and the other fails in a different way.

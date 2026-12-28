# Order delivery and retries

A store accepts an order and owes the customer a delivery. If the first attempt
fails, the store can keep the order on a retry list so a worker can try again.
If the store forgets the order, the worker has nothing to retry.

## Revisit the point where the order was lost

{workbench}`Open Model Workbench` and select **Order delivery and retries**.

1. Select `ScheduledRetry` and `DeliveredAfterAcceptance`, then choose
   **Run check**. The violation shows an order the store can forget.
2. Set **State** to `1`, just after the store accepts the order.
   Choose **List alternatives**. The list shows the possible next steps
   from that state and the status each would give the order.
3. Choose the `attempt` that sets the status to `RetryQueued`.
   The branch result says every fair continuation satisfies the pending
   obligation. Choose `Forgotten` and use **Replay continuation failure**
   to verify that the other branch can still leave the order undelivered.

## Change the scheduling rule

Select `BestEffort`, run a fresh check, and repeat the `RetryQueued` branch.
The retry is available. The worker can still wait forever without executing
it. In `ScheduledRetry`, weak fairness rules out postponing a retry that
stays enabled. In this model the retry stays enabled while the order is queued,
and taking it delivers that order.

Both scenarios still permit an attempt to forget an order. To check a design
that queues or delivers every accepted order, run `NeverForget`. This scenario
removes the `Forgotten` outcome and keeps the scheduling rule. The whole
bounded check now holds.

See the [worked design review](../order-delivery-review.md) to save
the retry failure, compare the exact loop, and replay the alternative
failure from the command line.

```{workbench-examples} order-delivery
```

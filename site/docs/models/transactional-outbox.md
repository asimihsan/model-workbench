# Transactional outbox

A store saves a paid order and sends a notice to a shipping service.
Suppose the store crashes after saving the order. Predict what the
shipping service can still learn when the worker restarts.

## Inspect the crash

Select `SplitWrite` and `NoticeRecoverable`. The witness starts with
`placeOrder`, then `crash`. At the final state, the order is saved,
the message queue is empty, and the worker has forgotten that it
needed to write an outbox entry. Replay the trace to verify the steps.

Now select `Outbox` and ask the same question. The order and the entry
are saved together. A worker can restart and find the notice.

## Follow a duplicate

Select `Outbox` and `AtMostOnce`. The worker publishes the notice,
crashes before marking it as sent, then publishes it again after
restart. Both notices reach the consumer and each produces an effect.

Select `Deduplicated` and run `DuplicateReceived`, then `AtMostOnce`.
The duplicate remains reachable. It has no second effect.

## Compare the scheduling assumptions

Run `EventuallyFulfilled` in `WeakRelay`. In the loop the worker
crashes and restarts. Publishing is available after each restart,
but the opportunity disappears at the next crash. `ScheduledRelay`
requires publishing if it is enabled repeatedly. Its separate check
holds under the stated scheduling assumptions.

Select `UnscheduledConsumer` and run `EventuallyFulfilled`. The relay
can publish the notice while the consumer leaves it in the queue
forever. No order has been fulfilled. `ScheduledRelay` adds weak
fairness for receiving, so a consumer that stays ready must receive.

The scope is one order with at most two sends. The message queue and
consumer's recorded effects survive worker crashes. Use the
[task guides](../how-to.md) to reproduce these checks from a terminal.

```{workbench-examples} transactional-outbox
```

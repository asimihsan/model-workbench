# Order delivery and retries

A store accepts an order and owes the customer a delivery. One delivery attempt can deliver the order, put it in a retry queue, or forget it.

Run `DeliveredAfterAcceptance` in `ScheduledRetry`. In the witness, select state 1, just after the store accepts the order. List the alternatives and check the outcome that queues a retry. The worker must eventually retry a queued order in this scenario. The full model still allows a delivery attempt to forget the order.

Run the same investigation in `BestEffort` to see a queued order wait indefinitely.

```{workbench-examples} order-delivery
```

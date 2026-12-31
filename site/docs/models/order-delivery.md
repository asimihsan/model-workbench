# Order delivery and retries

A store accepts an order. The first delivery attempt fails. You can put
the order on a retry list for a worker to pick up. Would you promise the
customer that the order will arrive?

Use the browser to test your prediction. You will change one decision in
a failing execution, then check whether the whole design keeps the promise.
The model has one order, `parcel`. The promise starts when the store
accepts it. An order that stays at `Placed` never starts that obligation.

## Revisit the point where the order was lost

1. {workbench}`Open Order delivery and retries <order-delivery>`.
   For this first experiment, switch the scenario to `BestEffort`.
   Check that the property is `DeliveredAfterAcceptance`, then choose
   **Run check**.
2. Set **State** to `1`, just after acceptance. Choose **List alternatives**.
   Look for three outcomes of `attempt` and **Wait in this state**.
3. Choose the `attempt` that sets the status to `RetryQueued`. Can the
   worker deliver the parcel? Can the customer still wait forever?
4. Choose **Replay continuation failure**. Check that replay succeeds.
   Which action could end the wait? Look at its guard and update in the
   model editor.

```{raw} html
<details><summary>Check your reasoning about the worker</summary>
<p>At <code>RetryQueued</code>, the guard of <code>retry(parcel)</code>
is true. Taking that action sets the status to <code>Delivered</code>.
The worker can deliver. The replay shows another possibility. The order
can stay queued forever while the worker does nothing. BestEffort requires
a continuously enabled first attempt to happen, but makes no such promise
about a retry.</p>
</details>
```

## Change the scheduling rule

Select `ScheduledRetry`. Choose **Coverage**, then **Check coverage**.
Find `attempt` under **Response coverage**. Three transitions start while
delivery is due. One delivers the parcel. The search stopped early.
Note the three attempts and one resolution before you switch scenarios.
Changing scenarios clears the coverage report.

Choose **Query**, then **Run check**. Return to state `1`,
list the alternatives and choose `RetryQueued` again. Compare the answer
for this branch with the verdict for the whole design. Can both be right?

Choose the `Forgotten` outcome of `attempt`. Replay this continuation
failure. Would scheduling the worker more often help here?

```{raw} html
<details><summary>Explain the two results</summary>
<p>ScheduledRetry adds weak fairness for the worker. If a retry stays
enabled, the worker must eventually run it. The queued order stays eligible
until that retry delivers it. Every fair continuation of this branch
therefore delivers the parcel.</p>
<p>The store can still forget the parcel instead of queuing it. The worker
cannot retry a forgotten order. That execution explains the violation
for the whole design.</p>
</details>
```

## Test a repair

Keep the scheduling rule and remove the option to forget the order.
Predict the result, select `NeverForget` and choose **Run check**.
Which two ways can the store now fulfill the promise?

Choose **Coverage**, then **Check coverage** under **Response coverage**.
Compare the `attempt` row with the same row under `ScheduledRetry`.
In `NeverForget` the search completes. Both attempts start while the
store owes delivery. One delivers immediately. The other queues the
parcel, so the worker still owes a retry. The `retry` row records the
remaining way to fulfill the promise. These rows count transitions
across executions. They do not describe one parcel taking both paths.

```{raw} html
<details><summary>Check the repaired design</summary>
<p>A <strong>Holds</strong> result covers every fair execution in this one-order scope.
The first attempt eventually runs after acceptance. It either delivers
directly or queues the parcel for the worker. A cutoff leaves the
question open. The model gives no deadline for delivery.</p>
</details>
```

Next, [compare two proposed repairs](../delivery-policy-tutorial.md).
For a command-line investigation of this store, use the
[worked design review](../order-delivery-review.md) to save the retry
failure, compare the exact loop and replay the alternative failure.

```{workbench-examples} order-delivery
```

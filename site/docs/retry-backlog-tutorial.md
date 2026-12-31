# Debug a retry backlog

Suppose you run a service with one worker and room for two jobs in its
queue. When a caller waits too long and sends a request again, that new
attempt is a retry. During an overload, both queue slots fill with retries
for callers who have since given up. After the overload clears, a fresh
request is still waiting outside the queue.

If the worker keeps taking jobs off the queue, will the fresh request
finish? In [Rollback](models/rollback.md), you checked what could happen
after both commands arrived. Here you will check whether something has
to happen at all.

Looking for duplicate requests instead? [Test a third queue slot](built-in-functions.md#retry-window)
to see whether the same request can wait in two places at once.

(compare-workers)=
## Would you deploy either worker?

Try this in a browser before reading the command-line walkthrough.
Two workers reserve space for the fresh request. Both claim that a
request can finish only after it enters the queue. Is that enough
reason to deploy either one?

1. {workbench}`Open Worker A <worker-a>`. Predict the result of
   `CompletionRequiresAdmission` in `ReservedCapacity`, then choose
   **Run check**. Write down what the result establishes.
2. Choose **Worker B** from **Example**, or
   {workbench}`open Worker B <worker-b>` in a second tab. Run the same check.
3. Find a check that distinguishes the workers. Explain what its result
   establishes for each worker. If you see a cutoff, leave the question
   open.

For an offline copy, download {download}`Worker A <worker-a.model>` and
{download}`Worker B <worker-b.model>`.

```{raw} html
<details><summary>First hint</summary>
<p>When does the rule apply? Read <code>completed implies admitted</code>. What would the rule
say about a worker that never reports a completion?</p></details>
<details><summary>Second hint</summary>
<p>Which state would exercise the rule? Run <code>FreshCompleted</code> on each worker. Look for a witness
where <code>completed</code> becomes true.</p></details>
<details><summary>Check your reasoning</summary>
<p>Both admission checks hold over ten states. Worker A can finish
the request. Worker B takes work off the queue but leaves
<code>completed</code> unchanged. Its search exhausts ten states without
a completion. The admission rule passes because its condition never
becomes true.</p>
<p>Now run <code>FreshCompletes</code>. Under the scheduling assumptions
in <code>ReservedCapacity</code>, Worker A guarantees completion once
overload clears. Worker B has a failing loop. One loop shows a possible
failure. In B's witness, choose <strong>Go to loop start</strong>.
In <strong>Full state</strong> at state 5, the queue is empty.
The request entered the queue, but <code>completed</code> is still
false. Choose <strong>Next</strong> to see the wait repeat.</p>
<p>The exhausted reachability check establishes that Worker B
cannot finish in any execution in this model.</p></details>
```

## Find a successful run

Build the [CLI from a local checkout](getting-started.md).
Run these commands from the repository root.

```sh
cli=target/release/model-workbench
model=examples/retry-backlog/retry_backlog.model
"$cli" check "$model" --scenario SharedCapacity --property FreshCompleted
```

Look for `found`. The worker can free a slot, the service can admit the
fresh request by adding it to the queue, and the worker can serve it.
That run shows the model permits useful work.

## Save a run that never finishes

```sh
trace=$(mktemp -d)/retry.trace.json
"$cli" check "$model" --scenario SharedCapacity --property FreshCompletes \
  --trace "$trace"
"$cli" replay "$model" "$trace"
```

Look for `violation`. Follow the repeating part of the trace. The worker
serves an expired retry. Another retry takes the slot, and the fresh
request is still waiting. Admission briefly has a chance to change the
queue, but that chance ends when the slot fills. Weak fairness requires
an action to run when it remains able to change the state. This loop can
repeat under weak fairness because the opportunity keeps disappearing.

## Try two repairs on the saved run

First require admission to happen if opportunities keep recurring.
Then keep weak fairness and reserve the slot for the waiting request.

```sh
"$cli" contrast "$model" --property FreshCompletes \
  --baseline SharedCapacity --alternative StrongAdmission \
  --baseline-trace "$trace"
"$cli" contrast "$model" --mode behavior --property FreshCompletes \
  --baseline SharedCapacity --alternative ReservedCapacity \
  --baseline-trace "$trace"
```

In the first report, find the fairness rule that excludes the loop.
In the second, find the retry call that the reserved slot blocks. Then
read the independent verdict in each report. Both alternatives guarantee
completion once overload clears. The model permits overload to continue
indefinitely. The result covers one worker, two slots, one fresh request,
and a continuing supply of expired retries.

Try [Order delivery and retries](models/order-delivery.md) in the browser.
Can you change one decision and still leave the customer waiting?

Continue with [Check whether a repair solves the whole problem](delivery-policy-tutorial.md)
to see two repairs that exclude the same loop and differ in their
independent checks. Try the [Startup tutorial](tutorial.md) to explore
a model with several configurations.

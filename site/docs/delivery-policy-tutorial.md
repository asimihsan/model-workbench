# Check whether a repair solves the whole problem

A message is stuck behind another item. One repair lets the service
bypass the earlier item. A second allows bypass but can also drop the
message. If both repairs rule out the wait you saw, would you ship either?

The model follows one message. In `Fifo`, the earlier item blocks delivery
forever. The model represents this with a disabled delivery action.
It does not simulate a queue or check every FIFO implementation.

## Compare the repairs in your browser

1. {workbench}`Open the delivery comparison <delivery-policy>`.
   The editor starts with `Fifo` and `Delivered` selected.
2. Expand **Compare two scenarios**.
   Choose **Behavior** and `Bypass`, then **Compare scenarios**.
3. Read what happened to the original execution. Then find the separate
   verdict for `Bypass`. What would each result tell a reviewer?
4. Change only the alternative to `BypassAndLoss` and compare again.
   Which answer changed? Choose **Replay baseline trace** and then
   **Replay alternative trace**. Check which policy each replay confirms.
5. Select `BypassAndLoss` as the main scenario, keep `Delivered` and
   choose **Run check**. This produces a fresh witness. Set **State**
   to `1`. Which action changed the message status? Can the service
   still deliver it?

```{raw} html
<details><summary>Check your explanation</summary>
<p>Both repairs enable delivery while the message is pending. Weak
fairness rules out ignoring a continuously enabled action forever.
Both comparisons therefore exclude the original waiting loop.
Bypass holds. BypassAndLoss permits <code>lose()</code> to run first.
Delivery then stays disabled, so waiting forever is fair.</p>
<p>Replay validates each execution against its own policy. The independent
check of Bypass establishes its guarantee for this model. A cutoff leaves
the unfinished question open.</p>
</details>
```

You can download the {download}`delivery model <delivery.model>` for offline use.
The browser computes a fresh baseline for each comparison. To share one
exact execution across both comparisons, follow the terminal steps below.

## Save the original failure

Build the [CLI from a local checkout](getting-started.md). Run the
following blocks in the same Bash session from the repository root.
The first check exits with status 1 for the expected violation.

```sh
cli=target/release/model-workbench
model=examples/delivery-policy/delivery.model
evidence=$(mktemp -d)
"$cli" check "$model" --scenario Fifo --property Delivered \
  --trace "$evidence/fifo.trace.json" || test "$?" -eq 1
"$cli" replay "$model" "$evidence/fifo.trace.json"
```

The check reports a violation. The trace shows the message staying
pending through a loop where nothing changes. The delivery action is
disabled, so weak fairness permits that loop. Weak fairness requires
an action to run if it remains enabled.

## Try both proposals on that loop

```sh
"$cli" contrast "$model" --mode behavior --property Delivered \
  --baseline Fifo --alternative Bypass \
  --baseline-trace "$evidence/fifo.trace.json" --trace-dir "$evidence/bypass"
"$cli" contrast "$model" --mode behavior --property Delivered \
  --baseline Fifo --alternative BypassAndLoss \
  --baseline-trace "$evidence/fifo.trace.json" --trace-dir "$evidence/bypass-loss"
```

Look for the fairness rejection in both reports. Delivery can now run
throughout the saved loop. Repeating the loop forever would violate the
same weak fairness assumption, since delivery never runs there.

Now read the independent alternative verdict in each report.

| Policy | Saved loop | Independent verdict |
| --- | --- | --- |
| Bypass | Excluded by fairness | Holds |
| Bypass and loss | Excluded by fairness | Violation |

## Replay the new failure

```sh
"$cli" replay "$model" "$evidence/bypass-loss/02-alternative.trace.json"
```

The new trace drops the message and then waits forever. After the loss,
delivery is disabled, so weak fairness permits the remaining loop.
The loss action is enough to make the second repair fail even though
it rules out the original execution.

This check covers one message and the declared weak fairness rule.
The earlier item is represented by the disabled FIFO delivery step.
See the [retry-backlog walkthrough](retry-backlog-tutorial.md) to investigate
a service that keeps admitting and running work.

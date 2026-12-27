# Check whether a repair solves the whole problem

Suppose your service has a message waiting behind an earlier item.
FIFO delivery serves the first item in line. In this model, that earlier
item stays ahead of the message, so the message can keep waiting.
You can let it bypass the earlier item. A second proposal also allows
the service to drop the pending message.

Both proposals let the message move. Will both guarantee delivery?

## Save the original failure

Build the [CLI from a local checkout](getting-started.md) and run the
commands from the repository root.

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

# Check which outcomes your model exercises

The garden and service-desk examples support the
[modeling skill](../../skills/model-checking/SKILL.md). They track
how external events and unsuccessful attempts affect an obligation.

## When either record is enough

At a service desk, a clerk can move on after recording service or
issuing a receipt. Either record is enough. A replacement key may
fit even when both recording effects are lost.

Run all eight declared cases from the repository root.

```sh
model-workbench check examples/outcome-inventory/grouped_effects.model --all \
  --work-limit 200000 --trace-dir grouped-effects-traces
```

| Recording effects lost | Try the key before deferring | Can defer with a key present |
| --- | --- | --- |
| None | Holds | Holds |
| Service record | Holds | Holds |
| Receipt | Holds | Holds |
| Both | Violation | Holds |

The failing execution receives and consumes fitting keys repeatedly.
Neither update records that service occurred. Under the restrictive
policy, deferral is disabled whenever a key is present, so deferral is
not continuously enabled. Weak fairness allows the retry loop.

Replay the saved trace with the same model to inspect the scheduling
reason.

```sh
model-workbench replay examples/outcome-inventory/grouped_effects.model \
  grouped-effects-traces/TryLosesBoth-NextCustomerServed.trace.json \
  --explain-fairness
```

These switches specify hypothetical losses. A separate implementation
investigation must establish whether the actual recording effects can
fail together.

Run the same comparison with automatic effect suppression by selecting
the two baseline scenarios.

```sh
traces=$(mktemp -d)
model-workbench sensitivity examples/outcome-inventory/grouped_effects.model \
  --scenario TryFirst --scenario Flexible --property NextCustomerServed \
  --mutate-effects --trace-dir "$traces"
```

Expect the same verdicts as the table above. The command returns 1
and names the exact derived model and checked trace for the joint loss.
Replay them together to verify that the attempt still consumes a
fitting key.

## When two policies share one failure

The service desk can close permanently under either policy.

```sh
model-workbench contrast examples/outcome-inventory/service_desk_closure.model \
  --mode behavior --property NextCustomerServed --baseline TryFirst \
  --alternative Flexible
```

The generated closure loop survives the comparison. The independent
check of `Flexible` also reports a violation. Another execution can
still distinguish the policies. Repeatedly receiving and trying an
unusable key is fair in `TryFirst`. In `Flexible`, deferral is enabled
throughout the loop, so weak fairness excludes that same execution.
Search for that second loop with explicit path bounds.

```sh
traces=$(mktemp -d)
model-workbench contrast examples/outcome-inventory/service_desk_closure.model \
  --mode distinguish-temporal --property NextCustomerServed --baseline TryFirst \
  --alternative Flexible --prefix-limit 1 --loop-limit 2 --trace-dir "$traces"
model-workbench replay examples/outcome-inventory/service_desk_closure.model \
  "$traces/01-baseline.trace.json" --explain-fairness
```

The saved baseline is the retry loop. The independently checked
alternative trace still shows closure.

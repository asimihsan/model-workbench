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

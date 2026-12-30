# Checking the claim

Check what triggers the promise. A deployment that never delivers either
command may satisfy “when quiescent, running equals intent” because it
never becomes quiescent. A positive reachability check for completion
provides evidence that the promise can be exercised. To test recovery,
look for the fault and the matching recovery in one execution.

Run these examples from a Model Workbench source checkout that matches
the binary. Use a fresh working copy or choose an unused trace name
before saving a trace. Run the commands one line at a time so an
expected exit status 1 does not stop the exercise.

```sh
model-workbench check examples/rollback/rollback.model --all --quality --work-limit 5000000
model-workbench check examples/rollback/rollback.model --scenario fifo --property Quiescent --work-limit 5000000
```

The first command reports the original check results and quality
observations. It exits 1 because the reorderable check fails. The second finds completion under FIFO. For a blocking
investigation, check both whether the enabling action ever occurs and
whether it occurs before the matching obligation is discharged.
Action coverage across scenarios helps identify a gap. It cannot prove
coverage during that specific interval.

```sh
model-workbench check examples/rollback/rollback.model --scenario reorderable --property ConvergedWhenQuiescent --work-limit 5000000 --trace skill-rollback.trace.json
model-workbench replay examples/rollback/rollback.model skill-rollback.trace.json --work-limit 5000000
model-workbench contrast examples/rollback/rollback.model --mode behavior --property ConvergedWhenQuiescent --baseline reorderable --alternative fifo --baseline-trace skill-rollback.trace.json --work-limit 5000000
```

The first check finds a violation, saves it, and exits 1. Replay confirms the
grounded execution. Contrast reports which call the FIFO policy blocks
and checks the FIFO guarantee separately. Read both results before
concluding that a repair works. In a progress comparison, a loop may
still close in both policies while only one permits it under fairness.

Try a design where every relevant action is present. In the garden,
the shed enables gathering tools and hail prevents watering. Predict
which of four settings exercise hail while still guaranteeing watering.

```sh
model-workbench check examples/outcome-inventory/garden.model --all --quality --work-limit 5000000
```

Only `Shed` holds. Hail is observed only in failing scenarios. The
`HailWithShed` result shows that fixing access to tools can leave a
separate problem. All four results match the declared expectations,
so the batch exits 0.

Now require `watered` in the guard for `hailFalls` and change the
expected verdict for `HailWithShed` to `holds`. Run the same command
on the edited model. Hail can now occur in a passing scenario, but
`while_pending` shows its absence before watering finishes. The
modified model never tests whether watering would finish through hail.

At the service desk, consider an execution where a replacement key
arrives and the clerk tries it. Ask whether the key can work and
whether a failed attempt prevents service to another person.

```sh
model-workbench contrast examples/outcome-inventory/service_desk.model --mode behavior --property NextCustomerServed --baseline TryInvalid --alternative DeferInvalid --work-limit 5000000
```

With an invalid key, the clerk can repeatedly receive and try
replacements while the next customer waits. The bounded scenario
allows arbitrary unsuccessful replacements to arrive. The alternative allows
deferral throughout that loop. Weak fairness excludes the loop when
the clerk never defers, even though the same calls are legal. The
independent alternative check also holds.

Use sensitivity to test modeled events in combination.

```sh
model-workbench sensitivity crates/cli/tests/fixtures/weather_events.model --scenario Everything --property PicnicGoesOn --events rain,wind,ants,lateGuests --work-limit 5000000 --cell-work-limit 100000
```

The weather example identifies rain and wind as an inclusion-minimal
failing set within the selected environment. The command exits 1
because the matrix contains violations. Compare the same event
settings before comparing minimal sets across policies. For example,
a repair that eliminates an unconditional failure can reveal a failure
that now requires hail. Inspect whether the same hail setting improved,
regressed, or remained equivalent. Redundant safeguards can legitimately
leave a verdict unchanged under single removal.

Every result applies to the modeled inputs, limits and assumptions.
A cutoff leaves exhaustive claims open. A successful replay is evidence
about one execution. A passing temporal property depends on the actual
fairness restrictions and whether its trigger can occur.

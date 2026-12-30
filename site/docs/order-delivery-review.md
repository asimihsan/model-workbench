# Design review of order delivery and retries

A shop accepts an order and must eventually deliver it. If delivery
fails, the shop can queue the order for retry. Suppose the retry worker
can run whenever the order is queued. Is that enough to guarantee
delivery? What if the shop can also forget the order?

## Finding

A queued order can wait forever under `BestEffort`. Adding weak
fairness for `retry(parcel)` excludes that execution. Weak fairness
requires a continuously enabled action to run eventually. In the queued
state, retry stays enabled until it delivers the parcel.

The `ScheduledRetry` policy still permits a different failure. An
attempt can forget the order, leaving nothing for the retry worker to
do. `NeverForget` removes that outcome and keeps the scheduling
assumption. The full bounded check holds under that policy.

| Policy | The saved queued execution | Independent verdict |
| --- | --- | --- |
| BestEffort | Strict replay validates the failure | Violation |
| ScheduledRetry | Weak fairness excludes the loop | Violation. A separate failure forgets the parcel. |
| NeverForget | Separate check with a changed binding | Holds |

The comparison covers one order, `parcel`. Every policy assumes weak
fairness for `attempt(parcel)`. The last two also assume weak fairness
for `retry(parcel)`. `BestEffort` and `ScheduledRetry` both bind
`mayForget = true` and allow the same transitions. `NeverForget` binds
`mayForget = false` and removes the forget outcome.

## Reproduce the queued failure

Build the CLI with the [getting started instructions](getting-started.md)
and run this task from the repository root with Mise. Choose a new
output directory. The task checks `BestEffort` and uses the native
continuation API to choose the transition that queues the accepted
parcel. It then replays the trace and checks the other policies.

```sh
cli="${CARGO_TARGET_DIR:-target}/release/model-workbench"
evidence=order-delivery-evidence
mise run check:order-delivery-review -- "$cli" "$evidence"
```

Share this directory with the design review. It contains the exact
model checked by the task, the checkout revision, the CLI version and
executable digest, both replayable traces and sequence diagrams, the
fairness contrast, and the separate `NeverForget` check. A failed task
leaves the files it produced for diagnosis. The task writes
`SHA256SUMS` after completing the checks.

Verify the files from inside the evidence directory before replaying
the traces.

```sh
(cd "$evidence" && sha256sum --check SHA256SUMS)
```

On macOS, use `shasum -a 256 -c SHA256SUMS` from inside that directory.
The checksums let reviewers detect changed or missing files. Strict
replay verifies the recorded executions against the copied model.

The diagram shows the prefix `accept(parcel)`, then `attempt(parcel)`
with destination `RetryQueued`. The parcel is still owed. The remaining
execution waits in that state forever. The diagram shows one replayed
witness for the selected branch, with no shortestness guarantee.

## Check what changes under fairness

```sh
model="$evidence/order_delivery.model"
"$cli" replay "$model" "$evidence/queued.trace.json"
"$cli" replay "$model" "$evidence/scheduled/02-alternative.trace.json"
"$cli" check "$model" --scenario NeverForget --property DeliveredAfterAcceptance
```

The contrast checks whether the saved loop satisfies the added fairness
obligation. Retry is enabled throughout that loop, and it occurs zero
times. In the independently checked alternative, the replayed failure
takes the `Forgotten` outcome. The separate `NeverForget` check evaluates
the changed transition system.

The saved-loop comparison answers whether this particular execution
satisfies the new assumption. The [browser walkthrough](models/order-delivery.md)
checks every modeled fair continuation of the queued branch. After the
selected attempt under `ScheduledRetry`, every fair continuation
satisfies the pending delivery obligation for this parcel. That branch
result and the whole-model violation can both hold. If a check reaches
a resource limit, retain the cutoff as an unresolved result.

The [delivery policy tutorial](delivery-policy-tutorial.md) supplies a
second comparison. Two policies exclude the same saved execution.
One holds on its own check and the other fails in a different way.

## Account for the declared checks

Generate a machine-readable inventory with the same executable you
will use to verify it. Run these commands once in the fresh evidence
directory. Preserve the edited review when you verify it later.

```sh
"$cli" review inventory "$model" > "$evidence/inventory.json"
"$cli" review draft "$model" "$evidence/inventory.json" > "$evidence/review.md"
```

The inventory lists the three declared checks in source order. Each
entry records the scenario, property, verdict, and evidence. Workbench
strictly replays any saved finite or temporal witness and records the
grounded fairness rules it can inspect for that configuration. The
exact source and executable digests travel with the inventory.

The draft reproduces the inventory before writing the digest and a
pending reference for each check. Edit the draft. Replace each pending
reference with a citation next to your explanation or an omission with
a reason. For example, the comments in a completed review can look
like this, with the digest retained from the draft.

```markdown
<!-- workbench-inventory: DIGEST -->
<!-- workbench-cite: 1 -->
<!-- workbench-cite: 2 -->
<!-- workbench-omit: 3 The transition change is discussed in a separate review. -->
```

```sh
"$cli" review verify "$model" "$evidence/inventory.json" "$evidence/review.md"
```

Drafting and verification first check the saved inventory against the
current source, executable, work limit, and declared checks. If they
match, Workbench reruns the declared checks, fairness inspections, and
strict replays. Both commands compare the reproduced inventory with
the saved bytes. Review verification also checks that each entry has
one citation or explicit omission.

A reviewer still needs to compare the prose with the evidence. The
inventory concerns individual declared checks. The saved-branch contrast above addresses
what happens to a particular execution under another policy.

Keep the inventory bytes as generated, including whitespace. Use
the same `--work-limit` on all three commands if you override the default.
The allowance applies independently to each check, replay, and
fairness inspection. A temporal result without a selected instance
leaves fairness inspection unresolved if constants remain unbound.

Exit status 3 indicates incomplete evidence, even when the review
lists every entry. Exit status 0 from `review verify` confirms
reproduction and marker coverage. An exit status 0 from `review draft`
can still leave every reference pending. Read the verdict for each cited
check before making a design claim.

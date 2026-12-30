# Can a workshop admit the same visitor twice?

A workshop has a morning session and an afternoon session. Reception can admit
someone who presents a waiting claim for the current session. Admission marks
the claim as used. When the afternoon starts, the desk may still have morning
claims waiting to be cleared.

Start with `SafeDesk`. It checks both admission rules independently. In
`ReusableClaim`, admitting a visitor leaves the claim waiting. Replay the
counterexample and watch the same claim record a second visit. In
`UncheckedSession`, admitting a visitor uses up the claim but overlooks its
session. The counterexample starts the afternoon after issuing a morning claim.

Admission checks alone do not guarantee cleanup. In `SafeDesk`, a stale claim
can remain in the queue through an indefinitely repeated stutter. In
`ScheduledCleanup`, each stale claim is continuously eligible for clearance
until it is cancelled. Weak fairness for that action is enough to rule out
the stalled execution. It leaves admission itself optional.

```{workbench-tutorial} workshop-claims
```

```{workbench-examples} workshop-claims
```

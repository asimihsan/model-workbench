# Test how many votes a decision needs

Suppose six replicas must agree whether to commit an operation. A replica
can choose zero or one. At most one replica may behave arbitrarily,
including sending different replies to different recipients. The original
thresholds in this example require four matching proposals to endorse
a value and four matching endorsements to decide it.

What happens if you lower either threshold to three so a replica can move
ahead sooner?

## Establish a decision and vary the fault count

Build the [CLI from a local checkout](getting-started.md) and run the
Fish commands from the repository root. Each block uses a fresh
evidence directory.

```{workbench-tutorial} ben-or-faults
```

In the one-fault scenario, A and B propose one, C through E propose zero,
and F can equivocate. The positive reachability check shows that a
correct replica can decide. Agreement holds in the same bounded model.
Allowing E and F to equivocate gives two correct replicas enough
conflicting endorsements to disagree.

Each recipient chooses a view with five distinct senders. To understand
the threshold, compare two sets of four supporters among six replicas.
They share at least two identities. With one faulty replica, at least
one shared identity is correct and sends a consistent message in that
phase. With two faulty replicas, those shared identities can both
equivocate. The trace demonstrates that the choices needed for
disagreement are actually reachable in the model.

## Change one guard at a time

```{workbench-tutorial} ben-or-thresholds
```

The original and both single-removal checks hold for this fixed input
and one round. The pair admits a counterexample. The sensitivity command
prints a joint violation and exits with status 1. Its saved trace is
bound to the generated model for the paired change.

Each contrast replays the same baseline trace and checks the alternative
independently. It also saves a Mermaid diagram in the evidence directory.

| Guard restored | First blocked call | Independent one-round result |
| --- | --- | --- |
| Endorse with four proposals | 5, `endorseZero(A)` | Holds |
| Decide with four endorsements | 9, `decideZero(A)` | Holds |

You can also run `SomeoneDecides` in the `NoDecisions` scenario. Agreement
still holds there, and the positive probe is unreachable. This check
distinguishes a protocol that agrees from one that simply prevents
decisions.

## Open the second round

In the [model guide](models/ben-or.md), select **Open in the workbench**.
Run `Agreement` in `RelaxedDecision` to see the disagreement, then replay it. Select
`Finality` to see what happens when a replica responds after deciding.
Repeat with `RelaxedEndorsement`.

```{workbench-tutorial} ben-or-two-rounds
```

The relaxed-decision finality trace contains these three responses.

```text
Round 1                      Round 2
11  A decides zero  ────▶   26  B decides one  ────▶   27  A decides one
                                 disagreement               overwrite
```

At call 11, A sees three endorsements for zero, including F's, and
records zero. Other recipients have too little matching support to adopt
an estimate. A reachable coin outcome moves those replicas toward one.
In round two they can endorse one, and B decides it while A still has
zero. When A responds again, it overwrites its own decision.

The relaxed-endorsement schedule reaches the same failures through a
different route. Its first round yields three honest endorsements for
zero and two for one. After A decides zero, the remaining recipients
can see enough endorsements to adopt either estimate. A permitted
combination of choices makes one the second-round decision.

Agreement asks whether replicas disagree in a state. Finality asks
whether one replica changes a decision across a transition. Both can hold
while replicas decide against a unanimous honest input. Check that
separately with `UnanimousValidity` in the one-round `AllInputs` scenario.
The original
thresholds satisfy both properties on these schedules. Neither original
schedule asks an already-decided replica to respond again. The
`RepeatedDecision` control exercises that behavior with unanimous inputs.

## Read the scope of the result

The one-round model explores alternatives in its finite receive-view
abstraction. The two-round model executes fixed recipient views and
response order, with branching for adoption and coin choices. The
independent oracle in `examples/ben-or/scheduled_oracle.py` verifies
those views and the grounded steps. The example covers agreement and finality in these
scopes. Coin outcomes are choices, so the model makes no claim about
probabilistic termination.

Use the five-million-unit browser budget for the scheduled cases. The
fixed one-round cases use a separate 25-million-unit budget in the
commands. The full one-round input inventory runs through
`mise run check:ben-or -- target/release/model-workbench --full`.

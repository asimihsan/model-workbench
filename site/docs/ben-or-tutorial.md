# Test how many votes a decision needs

Suppose six replicas must agree whether to commit an operation. A replica
can choose zero or one. At most one replica may behave arbitrarily,
including sending different replies to different recipients. The original
thresholds in this example require four matching proposals to endorse
a value and four matching endorsements to decide it.

You want replicas to decide sooner. Predict what will happen if you
lower the endorsement threshold, the decision threshold, or both.
Can the same change behave differently in the next round?

## Establish a decision and vary the fault count

Build the [CLI from a local checkout](getting-started.md) and run the
Fish commands from the repository root. Each block uses a fresh
evidence directory.

Before running the checks, write two sets of four identities from A through
F with the smallest possible overlap. Which identities would have to
equivocate for those sets to support conflicting choices in the same phase?

```{workbench-tutorial} ben-or-faults
```

In the one-fault scenario, A and B propose one, C through E propose zero,
and F can equivocate. The positive reachability check shows that a
correct replica can decide. Agreement holds in the same bounded model.
Allowing E and F to equivocate gives two correct replicas enough
conflicting endorsements to disagree.

Each recipient chooses a view with five distinct senders. A sender can
contribute at most one vote to that view.

```{raw} html
<details><summary>Check your two groups</summary>
<p>For example, ABEF and CDEF share E and F. In Default, E is correct
and sends a consistent message in that phase. In TwoFaults, E and F
can both equivocate. The counterexample shows that conflicting
decisions are reachable with two faults in this model.</p>
</details>
```

## Change one guard at a time

Write down which of your three proposals you would ship for this one-round
design. Compare the two repairs against the same failing execution.
For each repair, write down the first blocked call and the result of
checking the repaired design on its own.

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

Open the two-round example from the [model guide](models/ben-or.md).
Keep `RelaxedDecision` selected.

1. Run `Agreement` and choose **Replay trace**. Enter `26` in **State** and
   press Tab. Open **Full state**, then record the decisions for A and B
   before switching properties.
2. Run `Finality` and replay it. Inspect **State** `26` and `27`.
   Which replica changes its decision in the last call?
3. Try the same checks in `RelaxedEndorsement`. Does fixing just one
   guard preserve the result you found in the one-round exercise?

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
whether one replica changes a decision across a transition. The original
thresholds satisfy both properties on these schedules.
To see whether the schedules exercise the promise made by finality,
run `FirstRoundDecision` in `OriginalDecisionSchedule` and
`OriginalEndorsementSchedule`. Check whether either schedule can bring
a replica into round two with a decision already made.

Now try `RepeatedDecision`. Run `MatchingRepeat` and replay its witness.
Then check `Finality` for the same scenario. What evidence does this
add to the earlier successful finality checks?

```{raw} html
<details><summary>Compare the finality evidence</summary>
<p>Neither of the original pressure schedules permits a first-round
decision. The unanimous schedule produces a first-round decision and
allows a replica to repeat it in round two. The reachability witness
exercises that repeated response. The separate finality check holds
for the whole unanimous schedule in the model.</p>
</details>
```

## Read the scope of the result

The one-round model explores alternatives in its finite receive-view
abstraction. The two-round model executes fixed recipient views and
response order, with branching for adoption and coin choices. The
independent oracle in `examples/ben-or/scheduled_oracle.py` verifies
those views and the grounded steps. Coin outcomes are choices, so the
model makes no claim about probabilistic termination.

Agreement and finality can hold even if replicas decide against a
unanimous honest input. The native one-round `--full` command below
checks `UnanimousValidity` in `AllInputs` separately.

Use the five-million-unit browser budget for the scheduled cases. The
fixed one-round cases use a separate 25-million-unit budget in the
commands. The full one-round input inventory runs through
`mise run check:ben-or -- target/release/model-workbench --full`.

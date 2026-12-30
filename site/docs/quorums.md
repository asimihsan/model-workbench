# Design quorums before modeling consensus

A quorum is a set of participants whose responses are sufficient for a protocol phase. Quorum intersection can ensure that information available to one phase has a participant in common with another. That is a useful design constraint to explore, but a set-intersection calculation is not a complete agreement protocol.

This example follows the structural motivation in Howard, Malkhi and Spiegelman's [*Flexible Paxos: Quorum intersection revisited*](https://arxiv.org/abs/1608.06696), sections 3–5. It searches small named membership designs. There are no ballots, messages, proposed values, crashes or recovery actions in this model. The distinction is central to reading its results correctly.

## What is being chosen?

The universe contains four acceptors, `A` through `D`, and four named quorum slots. `P1a` and `P1b` belong to phase one; `P2a` and `P2b` belong to phase two. The membership relation says which acceptors belong to each slot.

A 4×4 Boolean membership table has **65,536 raw assignments**. Facts exclude empty quorums and require the two slots within each phase to differ. A quorum's member set may still be reused across different phases. After these restrictions there are exactly **44,100 permissive named designs**.

These are named assignments, not counts of equivalence classes under relabeling. Exchanging two acceptor names or quorum-slot names can produce a different counted assignment. This makes the independent oracle comparison precise.

The relation is constant throughout a query. There is no changing state and no transition execution. An instance query returns a complete table satisfying the facts and the chosen predicate.

## Why cross-phase intersection matters here

`CrossPhase` requires every phase-one quorum to intersect every phase-two quorum. The `Safe` scenario imposes this as a fact; `Permissive` leaves it optional. Exactly **17,648** admitted named designs satisfy cross-phase intersection.

The paper explains why the two phases can have different intersection requirements. This model tests the finite membership condition directly. `SamePhaseDisjoint` finds a design where at least one pair of same-phase quorums is disjoint while every cross-phase pair still intersects. Finding that design demonstrates that the structural cross-phase requirement does not imply same-phase intersection.

Conversely, `BadCrossPhase` under `Permissive` returns a design with a disjoint cross-phase pair. Under `Safe`, that predicate has no admitted matching design because the scenario fact excludes it. The scenario name denotes this structural admission rule. It must not be read as a proof that a full consensus implementation is safe.

## Intersection and availability are different questions

A design can satisfy cross-phase intersection yet become unusable after one acceptor fails. `SingleFailureAvailable` asks a stronger availability question: for **each** possible single failed acceptor, is there a remaining quorum in phase one and a remaining quorum in phase two that exclude it?

Exactly **24** of the safe named designs satisfy that condition. The query models failure by checking membership against each excluded acceptor; it does not execute a crash or recovery protocol. A surviving quorum means the structural design permits a phase to gather responses if its members can respond. It does not promise a latency or eventual completion bound.

The independent release oracle uses a small bit-mask enumeration and compares complete named design sets with the production generator. The agreement on 44,100, 17,648 and 24 is stronger than checking one plausible example, although it remains evidence about this finite structural model.

## Search, save and pin a design

Start with {workbench}`Flexible Paxos quorum design <flexible-paxos>`, scenario `Safe`, property `SamePhaseDisjoint`. The default five-million-work budget finds a matching design. Inspect the membership relation, save the configuration, and choose **Use configuration**.

Now ask `SingleFailureAvailable`. With the pin, the engine checks the exact design already selected. A no-match result means that assignment fails the new predicate. It does not imply that no other safe design is available after a single failure.

Choose **Clear pin** to search across safe designs. Expand **Advanced search options**.
Try **Automatic selection** under **Verification engine**, then
**Require exhaustive**. Choose **Run check** after each change.
A cutoff leaves the question open. Enter `20000000` in **Work limit** and run again
to complete the generic exhaustive search.

On this model, the native generic exhaustive search found a robust design
at **12,979,241** work units. Automatic selection used the owned solver
and found a different valid design at **4,615** units. Work measures
different operations in each engine. These counts explain why one check
can finish within the default **5,000,000** units while the other stops.
They do not measure elapsed time.

From the repository root, [build the CLI](getting-started.md#native-command-line). Run these commands in one shell.

```sh
evidence=$(mktemp -d)
target/release/model-workbench check examples/flexible-paxos/quorums.model --scenario Safe --property SamePhaseDisjoint --instance-out "$evidence/quorums.instance.json"
target/release/model-workbench check examples/flexible-paxos/quorums.model --scenario Safe --property SingleFailureAvailable --instance "$evidence/quorums.instance.json"
target/release/model-workbench check examples/flexible-paxos/quorums.model --scenario Safe --property SingleFailureAvailable --solver exhaustive --work-limit 20000000
```

The second command may intentionally return no matching configuration and exit status 1. That is an answer about the pin, not a command-line failure. It is also possible that the selected pin already has the requested availability property; inspect the actual outcome.

A configuration includes fixed policy bindings as well as membership. A `Permissive` artifact cannot be silently reused under `Safe`: `requireCross` differs. Source identity and scope must also match. Generate and save a Safe design before comparing its other declared predicates.

## Read the annotated membership model

The teaching display adds comments to the canonical model without modifying executable source bytes.

```{workbench-annotated} flexible-paxos
```

`NoDesign` is deliberately false. Exhausting that query provides a no-match path and supports exact enumeration comparison. It does not add a new protocol guarantee.

A future execution model could pin one of these designs, then introduce bounded proposers, ballots, accepted values, persistence and recovery. Only that additional behavior could support an execution-level agreement claim. The current example is useful earlier: it lets you compare membership assumptions and availability tradeoffs before committing to a protocol model whose state space is much larger.

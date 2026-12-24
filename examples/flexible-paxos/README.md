# Flexible Paxos quorum design

This structural model follows Howard, Malkhi, and Spiegelman, *Flexible Paxos: Quorum intersection revisited*, §§3–5. Every phase-one quorum must intersect every phase-two quorum. Quorums in the same phase may be disjoint.

Four acceptors and four named quorum slots produce 65,536 membership assignments. Each slot is nonempty, and the two slots within each phase differ. The independent bit-mask oracle and production generator agree on all 44,100 permissive designs and all 17,648 cross-intersecting designs. Exactly 24 safe designs retain an available quorum in both phases after every single-acceptor failure.

```sh
target/debug/model-workbench check examples/flexible-paxos/quorums.model --scenario Permissive --property BadCrossPhase
target/debug/model-workbench check examples/flexible-paxos/quorums.model --scenario Safe --property SamePhaseDisjoint --instance-out /tmp/quorums.instance.json
target/debug/model-workbench check examples/flexible-paxos/quorums.model --scenario Safe --property SingleFailureAvailable --instance /tmp/quorums.instance.json
target/debug/model-workbench check examples/flexible-paxos/quorums.model --scenario Safe --property SingleFailureAvailable --work-limit 20000000
```

The pinned third command checks the exact design found by the second command; it can report `instance-not-found` because cross-phase intersection does not ensure single-failure availability. The fourth command searches for a robust design and finds one within the explicit larger budget. The default five-million-work limit cuts off before the first robust design, which is not evidence that none exists.

A saved configuration includes the fixed `requireCross` policy. A `Permissive` artifact cannot be reused unchanged under `Safe`; incompatible fixed bindings are rejected. Source text and scenario scope must also match the artifact's identity contract.

This model does not execute Paxos ballots or prove protocol agreement. A future bounded protocol model can use pinned quorum designs, but must separately model proposer rules, persistence, recovery, and value selection before making execution-level claims.

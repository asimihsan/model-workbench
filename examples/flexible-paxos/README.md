# Flexible Paxos quorum design

This structural model follows Howard, Malkhi, and Spiegelman, *Flexible Paxos: Quorum intersection revisited*, §§3–5. Every phase-one quorum must intersect every phase-two quorum. Quorums in the same phase may be disjoint.

Four acceptors and four named quorum slots produce 65,536 membership assignments. Each slot is nonempty, and the two slots within each phase differ. The independent bit-mask oracle and production generator agree on all 44,100 permissive designs and all 17,648 cross-intersecting designs. Exactly 24 safe designs retain an available quorum in both phases after every single-acceptor failure.

```sh
cargo build --release --locked -p model-workbench-cli
evidence=$(mktemp -d)
target/release/model-workbench check examples/flexible-paxos/quorums.model --scenario Permissive --property BadCrossPhase
target/release/model-workbench check examples/flexible-paxos/quorums.model --scenario Safe --property SamePhaseDisjoint --instance-out "$evidence/quorums.instance.json"
target/release/model-workbench check examples/flexible-paxos/quorums.model --scenario Safe --property SingleFailureAvailable --instance "$evidence/quorums.instance.json"
target/release/model-workbench check examples/flexible-paxos/quorums.model --scenario Safe --property SingleFailureAvailable --work-limit 20000000
```

The pinned third command checks the exact design found by the second command; it can report `instance-not-found` because cross-phase intersection does not ensure single-failure availability. The fourth command searches for a robust design and finds one within the explicit larger budget. With `--solver exhaustive`, the generic search exceeds five million work units before its first robust design. Automatic selection can find a design within that limit.

## Compare bounded search methods

From the repository root, build one release binary with the optional
owned solver and run the comparison on Linux.

```sh
revision=$(git rev-parse HEAD)
MODEL_WORKBENCH_REVISION="$revision" cargo build --release \
  -p model-workbench-cli --features owned-structural-solver
python3 -I -B scripts/forgejo/compare-flexible-paxos.py \
  target/release/model-workbench "$revision"
```

The comparison checks all six queries against the independent quorum
oracle, then measures completed solves for the availability query,
which has 24 valid designs. It reports the ordinary default-budget
cutoff separately. Use elapsed time, CPU time and memory when comparing
the two methods. Each engine's work units explain where its own bound
was spent.

A saved configuration includes the fixed `requireCross` policy. A `Permissive` artifact cannot be reused unchanged under `Safe`; incompatible fixed bindings are rejected. Source text and scenario scope must also match the artifact's identity contract.

This model does not execute Paxos ballots or prove protocol agreement. A future bounded protocol model can use pinned quorum designs, but must separately model proposer rules, persistence, recovery, and value selection before making execution-level claims.

## Compare the two solvers on the same clauses

Run the native comparison on Linux from the repository root. First export
the target and facts clauses from the exact Workbench revision you will
measure.

```sh
revision=$(git rev-parse HEAD)
output=$(mktemp -d)
mise run bench:flexible-paxos-phases -- "$revision" "$output/phases" "$output/clauses"
mise run bench:flexible-paxos-native-comparison -- "$revision" \
  "$output/clauses" "$output/same-clause"
```

The task builds the pinned Constraint Solver probe, CaDiCaL and DRAT-trim.
The probe uses the scan-based learning mode used by the owned solver.
Each formula gets 30 interleaved fresh-process trials on one logical CPU.
The comparison records process startup and parsing alongside the solve.
It checks assignments and verifies CaDiCaL's contradiction proofs
separately from the timing trials.

Read `measurement/comparison.json` for paired distributions, resource
cutoffs and proof outcomes. The target and facts phases use different
formulas and have separate rows. This comparison measures the clause
solvers. Use the phase report for the costs of Workbench's typed lowering
and verification.

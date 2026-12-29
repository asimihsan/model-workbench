# A round of Byzantine consensus

Six replicas propose zero or one. Each correct replica receives a view
of exactly five distinct senders per phase. It endorses a value after
receiving four matching proposals and decides after receiving four
matching endorsements. A Byzantine sender can withhold messages or
send different replies to different recipients.

Run the fixed input where A and B propose one, C through E propose
zero, and F is Byzantine.

```sh
model=examples/ben-or/one_round.model
model-workbench check "$model" --scenario Default --property Agreement \
  --work-limit 25000000
model-workbench check "$model" --scenario EarlyBoth --property Agreement \
  --work-limit 25000000 --trace ben-or-disagreement.json
model-workbench replay "$model" ben-or-disagreement.json
```

Reducing either threshold to three preserves agreement in the modeled
round with one Byzantine replica. Reducing both admits disagreement.
The `TwoFaults` scenario also admits disagreement under the original
thresholds. Run the complete one-fault baseline by selecting
`AllInputs` with `--work-limit 1000000000`.

`NoDecisions` still satisfies agreement. The `SomeoneDecides` and
`EveryoneDecides` queries expose the difference by checking whether
decisions are reachable. Reachability establishes the existence of a
suitable execution. This model covers one round and has no probability,
fairness or termination claim.

The model checks whether a feasible receive view exists at each step.
Honest proposals and replies become available when their send action
runs. Recipients can choose different sender subsets and Byzantine
messages independently. This abstraction omits explicit network queues.
An uncertain reply contributes a sender to a view and contributes
zero votes toward either decision.

Run the independent receive-view oracle with Python 3.13 or newer.

```sh
python3 examples/ben-or/receive_oracle.py
```

The oracle chooses sender identities before choosing message values. Its
columns report the input assignments, reachable states, named edges,
assignments admitting disagreement, assignments violating unanimous
validity, assignments permitting some decision, and assignments
permitting all correct replicas to decide.

With a built native executable, run the fixed cases and independent
witness checks using `mise run check:ben-or -- target/debug/model-workbench`.
Add `--full` after the executable path to include the exhaustive
input scenarios.

The example draws on [Ben-Or's 1983
paper](https://doi.org/10.1145/800221.806707) and [Igor Konnov's
Apalache case study](https://protocols-made-fun.com/ben-or.html).

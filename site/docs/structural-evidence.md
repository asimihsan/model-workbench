# Check whether publishing requires staging

A publishing service keeps a table of grants. Each entry gives one team
permission to perform an operation. The service applies two rules.
Publishing requires review, and review requires staging. You want to find
out whether any legal table gives a team publish access without stage
access.

Save the following model as `publishing.model`.

```{literalinclude} ../../examples/structural-proof/publishing.model
:language: text
```

## Use the owned solver

Standard native CLI builds include the owned solver. Select it with
`--solver owned`. Use `--solver exhaustive` to request the ordinary
search explicitly, including for `check --all`. A plain check also
uses exhaustive search.

```sh
cargo build --release --locked -p model-workbench-cli
target/release/model-workbench check publishing.model \
  --scenario S --property Valid --solver owned --json-v1
```

Use `--no-default-features` on the build command for a CLI with
exhaustive checking only.

With both facts in place, the expected verdict is `holds`. The solver
searches for a legal table that breaks the rule. If it finds one,
Workbench checks the table against the original model and returns its
bindings. If the solver finds the violation formula unsatisfiable, Workbench
separately searches for a legal table. The returned legal table shows that
the facts admit at least one configuration. It can be the empty table.

Read the `evidence_basis` field to see what supports the verdict. The
`target`, `facts`, and `verification` fields show work for each phase
that ran. A work, storage, or evidence size limit can leave the check
unresolved.

## Ask Workbench to select an engine

Use `--json-v2` to see which engine ran and what evidence it produced.

```sh
target/release/model-workbench check publishing.model \
  --scenario S --property Valid --solver auto --json-v2
```

For this model, Workbench selects the owned solver. Read
`result.solver.reason` for the selection and `result.verdict` for the
outcome. A `checked_contradiction` for `target` means the independent
checker verified the contradiction. The returned table in `result.instance`
shows the rules still admit a legal arrangement. A `facts` contradiction
means no arrangement satisfies the rules.

`result.evidence.work` gives the work for each SAT phase. `cutoff` means
the investigation remains unresolved. A `violation` carries the table
that Workbench checked against the source model. Automatic selection
chooses the engine before search and uses that engine through completion
or cutoff.

For all declared queries, use `check --all --solver auto --json-v2`.
The report lists results in declaration order and applies the work limit
to each query. If one query encounters an error, subsequent queries can
still run. Each result includes its own solver selection and evidence.

Use `--instance PATH` with a single check to evaluate a saved
configuration. The typed evaluator checks the supplied configuration
and records `pinned_configuration` as the solver selection reason.
Save a replay file with `--trace PATH`, or use `--trace-dir DIRECTORY`
for a batch. A plain check and a v2 check without `--solver` both use
exhaustive search.
See the [report migration guide](check-report-migration.md) for reader examples.

## Check that both rules matter

Remove `PublishRule` and run the same check. Expect `violation` and
inspect `instance.bindings` for a team with publish access and no stage
access. Restore `PublishRule`,
remove `ReviewRule`, and check again. These two changes test whether the
invariant catches the defects that the rules are meant to prevent.

## Save and replay a proof

Restore both rules before saving a proof. Use a new destination each time
you export.

```sh
target/release/model-workbench check publishing.model \
  --scenario S --property Valid --solver auto --json-v2 \
  --proof-out publishing-v2.proof.json
target/release/model-workbench replay-proof publishing.model \
  publishing-v2.proof.json --scenario S --property Valid --phase target --json
```

A v2 check saves the transcript from its original solve. Its `--work-limit`
covers both the solver and the independent checker. If the destination
already exists, the command leaves it in place and reports the publication
failure under `proof` with exit code 2. The result still carries the
checked verdict.

The v1 interface also supports proof export.

```sh
target/release/model-workbench check publishing.model \
  --scenario S --property Valid --solver owned \
  --proof-out publishing.proof.json --json-v1
target/release/model-workbench replay-proof publishing.model \
  publishing.proof.json --scenario S --property Valid --phase target --json
```

The export checks the proof before saving it. Replay verifies the Boolean
contradiction again for the exact source, selection, and phase. A target
proof rules out violations in the compiled clauses. A nonvacuous hold
also carries a legal table checked against the source. When the facts
themselves are unsatisfiable, the saved proof uses the `facts` phase.

Forgejo checks retain the example's model, proof, check report, and replay
report as the `structural-proofs` workflow artifact. It also includes a
model with inconsistent facts and its verified `facts` proof.

Use `--proof-work-limit` to bound proof generation and checking during
export. Proof replay uses its own `--work-limit`. If proof export hits
a limit, the command reports the failed export alongside the completed
check. The check's original evidence basis still applies.

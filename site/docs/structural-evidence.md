# Check whether publishing requires staging

A publishing service keeps a table of grants. Each entry gives one team
permission to perform an operation. The service applies two rules.
Publishing requires review, and review requires staging. You want to find
out whether any legal table gives a team publish access without stage
access.

Save the following model as `publishing.model`.

```text
model Publishing {
  enum Team { News, Books, Sports, Arts, Science, Travel }
  enum Operation { Publish, Review, Stage, Archive, Read, Edit }
  enum Grant { Granted(Team, Operation) }
  const grants: Set<Grant>

  fact PublishRule = all t in Team:
    (Granted(t, Publish) in grants) implies (Granted(t, Review) in grants)

  fact ReviewRule = all t in Team:
    (Granted(t, Review) in grants) implies (Granted(t, Stage) in grants)

  invariant Valid = all t in Team:
    (Granted(t, Publish) in grants) implies (Granted(t, Stage) in grants)

  scenario S {}
  check Valid in S
}
```

## Use the owned solver

Build the CLI with the `owned-structural-solver` feature.

```sh
cargo build --release --locked -p model-workbench-cli \
  --features owned-structural-solver
target/release/model-workbench check publishing.model \
  --scenario S --property Valid --solver owned --json
```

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
  --scenario S --property Valid --solver owned \
  --proof-out publishing.proof.json --json
target/release/model-workbench replay-proof publishing.model \
  publishing.proof.json --scenario S --property Valid --phase target --json
```

The export checks the proof before saving it. Replay verifies the Boolean
contradiction again for the exact source, selection, and phase. A target
proof rules out violations in the compiled clauses. A nonvacuous hold
also carries a legal table checked against the source. When the facts
themselves are unsatisfiable, the saved proof uses the `facts` phase.

Use `--proof-work-limit` to bound proof generation and checking during
export. Proof replay uses its own `--work-limit`. If proof export hits
a limit, the command reports the failed export alongside the completed
check. The check's original evidence basis still applies.

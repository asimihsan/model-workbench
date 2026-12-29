# Does a receipt remember who endorsed a change?

Two reviewers can endorse either of two channels. The service records
the endorsement in a receipt. The author may not endorse their own
change. The model uses an enum for the endorsement and another enum
that carries that endorsement inside the receipt.

Run the ordinary check from the repository root.

```sh
model=examples/approval-recording/approval_recording.model
model-workbench check "$model" --scenario Review --property RecordedMatchesEndorsement
```

In this model, the two eligible reviewers can exchange identities. That
exchange must also rename the reviewer inside every endorsement and
every recorded receipt. With a Lab build that enables
`behavioral-reduction-study`, audit the exchange on the full graph.

```sh
model-workbench-lab payload-audit "$model" Review RecordedMatchesEndorsement \
  Reviewer FirstReviewer SecondReviewer 1000000
model-workbench-lab payload-audit "$model" Review RecordedMatchesEndorsement \
  Reviewer Author FirstReviewer 1000000
```

The first audit checks all nine reachable states. The second reports a
transition mismatch because the author is ineligible to endorse.
Changing the property to `NeverFirst` also makes the two eligible
reviewers distinguishable. The audit uses full exploration and supplies
a reference for qualifying a future search reduction.

To inspect the representative graph after the exact audit, add
`--reduce`. The preserving exchange gives five representatives. For
`NoReceipt`, the reduced traversal still returns a concrete two-action
violation and strictly replays it. A failed audit leaves the reduction
unstarted. The two traversals share one work limit, including the final
witness replay.

For the supported typed fragment, add `--certified` to check the
swap directly on the model expressions before searching. This mode
checks finite read domains when it cannot establish equivariance
from the expression structure. It reports the certificate cost and
returns a cutoff or an unsupported result when it cannot finish the
proof. Concrete violations still require strict replay.

Add `--projected` to require both the typed swap certificate and a
dependency projection. The key retains the slots needed by the
invariant and transitions, then canonicalizes those slots under
the same swap. The engine still replays any concrete violation in
the original model.

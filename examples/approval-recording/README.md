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

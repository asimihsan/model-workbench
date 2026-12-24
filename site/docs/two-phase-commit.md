# Keep a transaction's participants consistent

Imagine an order whose inventory reservation and payment are owned by different services. We want a decision that all participants can follow. This example asks one precise question: **can one participant be committed while another is aborted?** It models the decision protocol for one transaction, rather than the application data that transaction changes.

The finite source adapts [Quint's two-phase commit example](https://github.com/quint-co/quint/blob/07d7a1a69c2093b5bc656caf3b5dfefa0d766cd0/examples/classic/distributed/TwoPhaseCommit/two_phase_commit.qnt), itself derived from [Leslie Lamport's transaction-commit specification](https://github.com/tlaplus/Examples/blob/59fd4c8af32d7e4d6787a5547a8955a0e0aa893e/specifications/transaction_commit/TwoPhase.tla). The participant states and message rules follow that source. We add an intentionally unsafe timeout control and useful positive checks. This is a small executable protocol argument, not a claim that Workbench replaces transaction software.

## What preparing means

A participant starts in `Working`. It can prepare, promising to wait for the coordinator's decision, or abort before making that promise. Preparing sends a report. The coordinator may decide commit only after receiving every participant's prepared report. It may decide abort while undecided. Participants then consume the resulting decision.

Sending and receiving are separate actions. A prepared report remains available until the coordinator processes it; a commit message remains available until either participant receives it. The message sets never discard their entries, so repeated delivery is permitted. There are no clocks, packets, bounded queues or retransmission timers in this abstraction.

The crucial guard is visible in the source:

```text
  action decideCommit() when tm == Init and
    (all r in RM: r in receivedPrepared) {
    tm := TMCommitted
    commitMessage := true
  }
```

Both writes happen atomically. An action's unassigned variables stay unchanged in this DSL. The coordinator cannot decide both ways because either decision changes `tm` from `Init`.

## State, bounds and obligations

| State | Meaning |
| --- | --- |
| `state` | Each participant's `Working`, `Prepared`, `Committed` or `Aborted` state. |
| `tm` | Coordinator's undecided/commit/abort decision. |
| `preparedMessages` | Participants whose prepared reports have been sent. |
| `receivedPrepared` | Reports the coordinator has processed. |
| `commitMessage`, `abortMessage` | Persistent decision messages. |

The default scenarios have exactly two participants and one transaction. None of these variables is reset: crashes and recovery are absent, so this example establishes no storage durability. There is no fairness assumption forcing preparation, a coordinator decision or delivery. A successful execution is possible; unconditional termination is not claimed.

`Consistent` examines every participant pair and forbids a committed/aborted pair. `Factored` states the same condition as “no participant is committed, or no participant is aborted.” It avoids a nested scan. The two formulations have the same verdict and explored graph, but can consume different semantic work. A smaller work total is not by itself a measured latency improvement.

## Run the correct protocol and the broken timeout

```{workbench-tutorial} two-phase-commit
```

The broken check exits with status **1**, as expected for a discovered violation. Its shortest two-participant failure takes seven actions:

1. Both participants prepare.
2. The coordinator receives both prepared reports.
3. The coordinator commits.
4. One participant receives commit.
5. The other participant timeout-aborts independently.

The first two items each contain two actions. At the endpoint one participant is `Committed` and the other is `Aborted`. A timeout does not revoke the prepared promise. Making the coordinator slow is sufficient to expose why that local decision is unsafe; no particular timeout duration is needed.

`AllCommitted` finds a successful safe execution. That check matters because an invariant could otherwise hold in an unusable model that never commits. Replay validates the saved selected execution, not all possible executions.

## Explore a scope ladder

| Participants | Safe states | Safe named edges | Broken states | Broken named edges |
| --- | ---: | ---: | ---: | ---: |
| 2 | 56 | 141 | 81 | 268 |
| 3 | 288 | 1,037 | 459 | 2,168 |
| 4 | 1,568 | 7,393 | 2,673 | 16,432 |
| 5 | 8,832 | 51,665 | 15,795 | 119,588 |

Independent tests represent messages as bitmasks and participants as small integers. They exhaust the direct graph, compare complete state and named-edge counts with Workbench, and validate every action, argument and destination in returned witnesses. The oracle also establishes each broken witness's minimum length. Five-participant acceptance runs separately in release mode with a 50-million-work budget.

The five-participant pairwise check needs more than the default five-million-work budget. A cutoff is inconclusive; it does not mean safe or unsafe. The `Defined` invariant is deliberately true and is used only to enumerate complete graphs for comparison. Its holding result says nothing useful about transaction consistency.

For crash recovery, start a different model with explicit persistent logs, lost volatile state and recovery actions. The [durable inbox tutorial](durable-inbox.md) demonstrates that distinction at a smaller storage boundary.

## Read the executable source

```{workbench-examples} two-phase-commit
```

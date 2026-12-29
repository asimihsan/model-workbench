# Can a paid order lose its shipping notice?

A store saves an order in its database. The shipping service learns about
the order through a message. Suppose the store crashes after saving the
order but before recording a message to send. What can the shipping
service recover after the store restarts?

The [model](outbox.model) follows one order. An outbox is a durable list of
messages to send. Writing to that list in the same database transaction
as the order gives a worker something to send after a restart.

## Find the lost notice

Run these commands from the repository root with Model Workbench on your
path.

```sh
model=examples/transactional-outbox/outbox.model
evidence=$(mktemp -d)
model-workbench check "$model" --scenario SplitWrite \
  --property NoticeRecoverable --trace "$evidence/lost.json"
model-workbench replay "$model" "$evidence/lost.json"
```

The check finds a two-action violation. The store saves the order, then
crashes before writing the outbox entry. It forgets the pending write.
The database still contains the order.

## Check the repair

```sh
model-workbench check "$model" --scenario Outbox --property NoticeRecoverable
model-workbench check "$model" --scenario Outbox --property AtMostOnce
model-workbench check "$model" --scenario Deduplicated --property DuplicateReceived
model-workbench check "$model" --scenario Deduplicated --property AtMostOnce
```

`Outbox` keeps a route to fulfillment after the crash. Its worker can
still send the notice, crash before marking it as sent, and send it
again. Without deduplication the shipping service acts twice.
`Deduplicated` still admits both deliveries. Its shipping service
records one fulfillment for this order.

## Check what makes progress possible

```sh
model-workbench check "$model" --scenario WeakRelay --property EventuallyFulfilled \
  --trace "$evidence/relay.json"
model-workbench contrast "$model" --mode fairness --property EventuallyFulfilled \
  --baseline WeakRelay --alternative ScheduledRelay \
  --baseline-trace "$evidence/relay.json"
```

Under weak fairness, the worker must publish if publishing stays
enabled. Repeated crashes interrupt that eligibility. The worker can
restart indefinitely without sending. The stronger schedule requires
publishing when opportunities recur, and it also requires a worker
that stays able to restart and a consumer that stays able to receive
to act. The contrast rejects the original loop and runs a separate check
of the stronger scenario.

Now remove the receiving assumption while leaving the relay assumptions
in place.

```sh
model-workbench check "$model" --scenario UnscheduledConsumer \
  --property EventuallyFulfilled
```

The relay publishes and the notice stays queued. The consumer can wait
forever, so publishing alone cannot guarantee fulfillment. The
`ScheduledRelay` scenario adds weak fairness for receiving.

The conclusions cover one order and at most two sends. The queue
survives each modeled worker crash. The consumer survives and records
the effect atomically. The example therefore leaves consumer failures
and ordering among multiple orders for separate models.

[Background on the transactional outbox pattern](https://microservices.io/patterns/data/transactional-outbox.html)

## Check durable publication with Boolean induction

The Boolean model isolates the publication guarantee. The Atomic
scenario commits an application change and its outbox entry
together. The relay publishes a queued entry. Speculative permits
an early enqueue, so the relay can publish before commit.

Build the diagnostic lab with the `checked-induction-study` feature.
Run these checks with separate limits for search and proof verification.

```sh
"$LAB" induction examples/transactional-outbox/inductive_outbox.model Atomic \
  DurablePublication 1000000 1000000
"$LAB" induction examples/transactional-outbox/inductive_outbox.model Atomic \
  DurableQueue 1000000 1000000
"$LAB" induction examples/transactional-outbox/inductive_outbox.model Speculative \
  DurablePublication 1000000 1000000
```

| Scenario and check | Result | Evidence |
| --- | --- | --- |
| Atomic, DurablePublication | Non-inductive | The relay can leave a state with a queued entry and an uncommitted transaction. Atomic search never reaches that state. |
| Atomic, DurableQueue | Holds | The initial state and every declared action preserve the stronger guarantee. Each contradiction was independently checked. |
| Speculative, DurablePublication | Non-inductive | Replaying the ordinary counterexample reaches the same problematic relay step through an early enqueue. |

Use ordinary checking and strict replay to establish a reachable failure.

```sh
evidence=$(mktemp -d)
model=examples/transactional-outbox/inductive_outbox.model
model-workbench check "$model" --scenario Speculative \
  --property DurablePublication --trace "$evidence/early-publication.json"
model-workbench replay "$model" "$evidence/early-publication.json"
```

The report identifies obligations by source action order. A search or
verification cutoff carries its phase. Search work covers admission,
lowering, solving and checks during solving. Verification recompiles
the same obligations and independently checks the retained clauses
against the exact model and property. The report is a summary for
this experiment. Verification takes place within the command.

The native regression also adds 16 independent one-way status
changes. The Atomic model can then reach 196,608 combinations.
The test requires the ordinary checker to reach traversal and hit
its limit, then requires induction and verification together to stay
within that same work allowance.

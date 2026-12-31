# Worked examples

Choose a problem to read its modeling purpose, assumptions, declared questions, interpretation of results and source. Each page reads the shared catalog and canonical model directly; the browser uses the same files.

```{workbench-catalog}
```

```{toctree}
:hidden:

models/packages
models/rollback
models/order-delivery
models/session-reads
models/fair-lock
models/ben-or
models/retry-ack
models/rack-failover
models/startup
models/fencing
models/flexible-paxos
models/two-phase-commit
models/workshop-claims
models/durable-inbox
models/transactional-outbox
models/print-shop
models/photo-submission
models/library-enrollment
models/numbered-tickets
models/copied-logbook
models/replacement-binders
models/shortest-queue
models/room-four
models/weather-display
models/museum-directory
models/recipe-labels
models/review-receipt
```

Package, rollback and lock expectations also have Alloy/Quint references. Retry, rack, startup, fencing and quorum checks use independent finite oracles. These are bounded conformance controls, with their limits explained on each page. For a guided sequence, start with [service startup](tutorial.md); for the underlying vocabulary, read [foundations](foundations.md).

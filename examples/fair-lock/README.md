# Can one client wait forever for a lock?

Two clients share a lock. A client must acquire it before entering a
critical section, where only one client can run at a time. A waiting client
can acquire the lock when it is free. If the other client keeps winning,
does the waiting client ever get a turn?

In the [model](fair_lock.model), weak fairness requires an action that
stays enabled to eventually run. The waiting client's acquire action is
enabled whenever the lock is free, then disabled when the other client
takes it. Strong fairness also covers an action that keeps becoming
enabled.

## Compare the scheduling assumptions

From the repository root, run the contrast on the bundled model.

```sh
cargo build --release -p model-workbench-cli
target/release/model-workbench contrast examples/fair-lock/fair_lock.model \
  --property NoStarvation --baseline Weak --alternative Strong
```

The report identifies the acquire obligation that rejects the selected
weak-fair loop. It also reports a separate holding check for `Strong`
across eight reachable states. The first result explains what happens to
one execution. The second covers the two-client model under its strong
fairness assumptions.

See the [Fair Lock contrast guide](../../site/docs/how-to.md#explain-what-rules-out-a-counterexample) and
the [worked examples catalog](../catalog.json).

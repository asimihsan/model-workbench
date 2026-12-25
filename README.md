# Model Workbench

Model Workbench explores how a design can fail before you implement it.
Write a small model of the rules, check a guarantee, and replay the sequence
of events that breaks it.

![The browser workbench shows the Rollback source beside a violation of ConvergedWhenQuiescent.](docs/images/rollback-counterexample.png)

## Why model a design?

A test usually exercises the sequence you wrote down. Delayed messages,
retries, and crashes can produce sequences you didn't think to test. A model
lets you choose which events are possible and ask a checker to explore their
different orders within a finite scope.

## Try a rollback

An operator sends an upgrade to V2, then a rollback to V1. The device applies
each command when it arrives. Once both commands are delivered, should the
device be running the operator's final choice?

The [complete model](examples/rollback/rollback.model) records the intended
and running versions separately. This excerpt shows the delivery action and
the guarantee we want to check.

```text
action deliver(id: MessageId) when
  queueCanTake(pending, id, order == Fifo)
{
  pending := removeFirst(pending, id)
  running := put(running, payload(id).to, payload(id).release)
}

predicate Quiescent =
  published == {Upgrade, RollbackCommand} and pending == []

invariant ConvergedWhenQuiescent =
  Quiescent implies running == intent
```

An `action` can run when its guard holds. The invariant says the device's
running version should match the requested version once both commands have
been sent and the queue is empty.
A `scenario` supplies the concrete devices and delivery rules. Inheritance
lets the second scenario vary only the ordering assumption.

```text
scenario fifo {
  scope Device = {bus}
  bind target = bus
  bind order = Fifo
}

scenario reorderable extends fifo {
  bind order = Reorderable
}

check ConvergedWhenQuiescent in fifo
check ConvergedWhenQuiescent in reorderable
```

### Check it from the terminal

Clone this repository and install [Rustup](https://rustup.rs/). Run the
following from the checkout. Cargo selects the pinned toolchain.

```sh
cargo build --locked --release -p model-workbench-cli

cli=target/release/model-workbench
model=examples/rollback/rollback.model

"$cli" check "$model" --scenario fifo \
  --property ConvergedWhenQuiescent
"$cli" check "$model" --scenario reorderable \
  --property ConvergedWhenQuiescent --trace rollback.trace.json
```

The FIFO check reports `verdict=holds` across six states. The reorderable
check reports `verdict=violation` and exits with status 1. Its four-step
witness ends with the operator expecting V1 while the device runs V2. The
rollback arrives first, allowing the delayed upgrade to undo it.

![At the final witness step, Upgrade arrives late. The intended version is V1 and the running version is V2.](docs/images/rollback-witness.png)

Replay the saved witness against the same model.

```sh
"$cli" replay "$model" rollback.trace.json
```

Use a fresh trace path if you repeat the check.

### Export a sequence diagram

Add `--mermaid` to the reorderable check to write its witness as a Mermaid
sequence diagram. This check still exits with status 1.

```sh
"$cli" check "$model" --scenario reorderable \
  --property ConvergedWhenQuiescent \
  --mermaid rollback.mmd \
  --lane publish=Operator:Channel \
  --lane deliver=Channel:Device
```

Read the arrows from top to bottom. In steps 1 and 2 the operator sends
the upgrade to V2, then the rollback to V1. In steps 3 and 4 the channel
delivers the rollback first and the upgrade last. The shaded step marks
the violation. The queue is empty and the device runs V2, although the
operator requested V1.

![The operator sends the upgrade first, but the device receives it last. The highlighted final step shows the empty queue and the device running V2.](docs/images/rollback-sequence.png)

[View the Mermaid source](docs/images/rollback-sequence.mmd).

The `--lane` flags give each action a sender and receiver in the diagram.
Use a fresh diagram path each time you export.

### Explore the witness in your browser

Install [Mise](https://mise.jdx.dev/), then build and serve the browser
workbench from your checkout. The browser runs the same engine in a local
WebAssembly Worker.

```sh
mise trust ./mise.toml
mise install --locked rust node python uv bun \
  github:wasm-bindgen/wasm-bindgen
mise run site:build
mise run site:serve
```

Open [Rollback in the local workbench](http://127.0.0.1:8097/workbench/?example=rollback).
Select `reorderable` and `ConvergedWhenQuiescent`, then run the check. Step
through the witness to see the content of the queue and both version maps
change. Use **Replay trace** to verify the trace against the current source.

## What to try next

After building the CLI, add it to your path from the checkout root.
Then open an example README and follow its working directory instructions.

```sh
export PATH="$PWD/target/release:$PATH"
```

| If you want to explore… | Start with |
| --- | --- |
| Recovery after a notification disappears | [Print Shop](examples/print-shop/README.md) |
| A form that is numbered early and filed late | [Numbered Tickets](examples/numbered-tickets/README.md) |
| "Nothing new" from a copy that is behind | [Copied Logbook](examples/copied-logbook/README.md) |
| A forecast reply that is older than a known revision | [Weather Display](examples/weather-display/README.md) |
| A directory snapshot that skips a stream update | [Museum Directory](examples/museum-directory/README.md) |
| A label that arrives before the recipe it needs | [Recipe Labels](examples/recipe-labels/README.md) |
| A late old copy that replaces a newer one | [Replacement Binders](examples/replacement-binders/README.md) |
| A broken server that looks the least busy | [Shortest Queue](examples/shortest-queue/README.md) |
| A health check that somebody else answers | [Somebody Is in Room 4](examples/room-four/README.md) |
| Stale writes after a lease changes hands | [Fencing](site/docs/fencing.md) |
| Deduplication across a crash | [Durable Inbox](site/docs/durable-inbox.md) |
| Which quorum sets intersect and stay available after one failure | [Flexible Paxos](examples/flexible-paxos/README.md) |

Follow the [tutorial](site/docs/tutorial.md) to generate a startup graph,
check two policies, and replay a failure.
The [how-to guides](site/docs/how-to.md) cover CLI workflows, and the
[language reference](site/docs/reference.md) explains the constructs and
their limits. The [example catalog](examples/catalog.json) lists the full
set of runnable models.

## Compare fairness settings from Rust

Fair Lock checks whether a waiting client eventually acquires the lock.
Weak fairness admits a starvation trace. Strong fairness satisfies the
same property in the same finite instance.

```sh
cargo run -p model-workbench --example fairness_graph_reuse
```

The [Rust example](crates/workbench/examples/fairness_graph_reuse.rs)
opts into `compare_fairness_reusing_graph`. One comparison can reuse
a completed graph across named scenarios with the same model binding.
Each probe still pays the ordinary work charge and finds its own result
and witness. Use `compare_fairness` for fresh checks throughout.

To ask whether a sufficient setting is minimal, supply the finite set
of scenarios and an explicit order through `compare_fairness_minimality`.
In the [Fair Lock minimality example](crates/workbench/examples/fairness_minimality.rs),
Weak has coordinate `0` and Strong has coordinate `1`. Strong is minimal
in this two-scenario set because its only predecessor violates the
property. An incomplete predecessor check leaves minimality unresolved.

```sh
cargo run -p model-workbench --example fairness_minimality
```

## What a result means

A result of `holds` covers the selected finite scenario when the search
exhausts its state space. A violation supplies a reachable counterexample.
A resource cutoff leaves the question open. The language also supports
reachability and bounded-model progress checks with explicit fairness
assumptions. See the [semantics](semantics.md) for the exact rules.

## Development

See [contributing](site/docs/contributing.md) for checks and
[architecture](site/docs/architecture.md) for the engine, CLI, and browser
boundaries. The [profiling lab](crates/lab/README.md) documents how to
measure native execution.

## License

The code and original examples are available under the
[Mozilla Public License 2.0](LICENSE). Third-party materials retain
their own licenses and notices.

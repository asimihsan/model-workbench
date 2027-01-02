# Model Workbench

Your company sells software that runs on a customer's device. The device
runs V1, the first version. Your team makes V2 available as a new
**release** and sends the device an instruction to install it.

Before the device reports back, you discover a bug in V2. You send a
second instruction to return to V1. That's a **rollback**. When both
instructions have arrived, what should the device be running?

You'd expect V1, because that was your last instruction. But the rollback
can arrive first, when the device is already on V1. The delayed upgrade
then installs V2. Both instructions arrived, and the device ended up on
the version you wanted to roll back.

Model Workbench explores the possible executions of a small design. It
can find the sequence that breaks a guarantee, show what a proposed fix
does to that sequence, and check the revised design separately.

![The last witness step delivers the delayed upgrade. The operator expects V1 and the device runs V2.](docs/images/rollback-witness.png)

## Check it from the terminal

Install [Rustup](https://rustup.rs/) and run these commands from the
repository root. Cargo selects the pinned toolchain. The `fifo` scenario
uses first-in, first-out delivery, so commands arrive in the order they
were sent. `ConvergedWhenQuiescent` asks whether the device matches the
operator's final choice once both commands have arrived.

```sh
cargo build --locked --release -p model-workbench-cli

cli=target/release/model-workbench
model=examples/rollback/rollback.model
traces=$(mktemp -d)

"$cli" contrast "$model" --mode behavior \
  --property ConvergedWhenQuiescent --baseline reorderable --alternative fifo \
  --trace-dir "$traces"
"$cli" replay "$model" "$traces/01-baseline.trace.json"
"$cli" check "$model" --scenario fifo --property Quiescent
```

1. **See the failure.** Replay shows four steps. You send the upgrade,
   send the rollback, and the device receives the rollback before the upgrade.
2. **Test the fix on that sequence.** The first-in, first-out rule
   blocks the third call, the attempt to deliver the rollback first.
   The upgrade is still at the front of the queue.
3. **Check the revised design.** A separate search explores all six
   reachable states under FIFO and finds that the guarantee holds.
   The final command reports `found`, showing a reachable state
   in which both commands have arrived.

Both messages can arrive, and the model also permits waiting forever.
The guarantee applies once both have arrived. The model covers one
device, two commands, and delivery order.

Read the [Rollback walkthrough](examples/rollback/README.md) to see
how the model encodes the guarantee, save a counterexample, or export
its sequence diagram.

## Open the local browser preview

Install [Mise](https://mise.jdx.dev/), then build and serve the browser
workbench from the checkout. The preview runs the same Rust engine
in a local WebAssembly Worker.

```sh
mise trust ./mise.toml
mise install --locked rust node python uv bun \
  github:wasm-bindgen/wasm-bindgen
mise run site:build
mise run site:serve
```

Open [Rollback in your local Workbench](http://127.0.0.1:8097/workbench/?example=rollback).
Select `reorderable` and `ConvergedWhenQuiescent`, run the check, and
step through the witness.

## Use the MCP server

The [Model Workbench MCP server](crates/mcp/README.md) exposes the modeling tools,
searchable documentation, checked examples, and the bundled modeling skill.

## Keep investigating

From the checkout root, add the binary to your path for guides that use
`model-workbench` directly.

```sh
export PATH="$PWD/target/release:$PATH"
```

- Learn to generate a configuration, check a property, and replay a
  failure in the [service startup tutorial](site/docs/tutorial.md).
  With the local preview running, open the [rendered tutorial](http://127.0.0.1:8097/docs/tutorial/).
- Compare fairness, inspect a failing schedule under a changed policy,
  or measure what a property exercises in the [task guides](site/docs/how-to.md).
- Follow the [delivery policy tutorial](site/docs/delivery-policy-tutorial.md)
  to see two repairs that exclude the same failure and have different verdicts.
- Explore a missed notification in [Print Shop](examples/print-shop/README.md),
  retries across a crash in [Durable Inbox](site/docs/durable-inbox.md),
  or the [full example catalog](examples/catalog.json). Run the Print Shop
  commands from `examples/print-shop`.
- Look up the [language and interfaces](site/docs/reference.md) or read
  [what a model can tell you](site/docs/foundations.md).

The Rust examples show [graph reuse](crates/workbench/examples/fairness_graph_reuse.rs)
and [minimality among listed fairness settings](crates/workbench/examples/fairness_minimality.rs).

See [contributing](site/docs/contributing.md) and [architecture](site/docs/architecture.md)
for development. The code and original examples use the
[Mozilla Public License 2.0](LICENSE). Third-party materials retain their own licenses and notices.

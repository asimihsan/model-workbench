# Getting started

Start with [Can an upgrade undo a rollback?](models/rollback.md)
You can run the model on the page without installing anything.
Predict which release the device will run, replay the failure, then
test whether ordered delivery fixes it. Try stopping delivery altogether.
Can a passing check hide a broken device?

The {workbench}`browser workbench` needs no installation. Choose **Startup dependencies**, generate a graph, save its configuration, and compare properties on that same graph. A cutoff means the selected exploration is incomplete.

## Native command line

Install [Rustup](https://rustup.rs/) and run these commands from the repository root.
Cargo selects the version in `rust-toolchain.toml`.

```sh
cargo build --locked --release -p model-workbench-cli
target/release/model-workbench check examples/fair-lock/fair_lock.model --scenario Weak --property BothWaiting
```

The result names the finite scope and selected operation. This query finds two requests that leave both clients waiting. Use the [tutorial](tutorial.md) to save a configuration, discover a bug, and replay a witness.

## Understand a result

| Result | Meaning |
| --- | --- |
| Holds | Exploration exhausted without violating the selected invariant or response property. |
| Found / instance-found | A reachable state or structural configuration satisfies the query. |
| Violation | A finite counterexample or a repeating lasso violates the property. |
| Unreachable / instance-not-found | Exhausted exploration found no match. |
| Cutoff | A resource bound ended exploration; the property remains unresolved. |
| Unsupported / input / evaluation error | The request could not be checked; inspect its diagnostic. |

An exhausted result applies to the modeled scope, transitions, and assumptions. Changing the number of nodes, capacities, or failure rules asks a different question.

# Getting started

Start with [Can an upgrade undo a rollback?](models/rollback.md)
You can run the model on the page without installing anything.
Predict which release the device will run, replay the failure, then
test whether ordered delivery fixes it. Try stopping delivery altogether.
Can a passing check hide a broken device?

To explore other schedules, {workbench}`open Rollback in the workbench <rollback>`. Choose `fifo` and `ConvergedWhenQuiescent`.
Choose **Run check**. Switch to `reorderable` and run the check again. A cutoff leaves the question open.

(native-command-line)=
## Native command line

To repeat the investigation in a terminal, install [Git](https://git-scm.com/downloads)
and [Rustup](https://rustup.rs/). Clone [Model Workbench](https://github.com/asimihsan/model-workbench)
and build the CLI. Cargo selects the version in `rust-toolchain.toml`.

```sh
git clone https://github.com/asimihsan/model-workbench.git
cd model-workbench
cargo build --locked --release -p model-workbench-cli
target/release/model-workbench check examples/rollback/rollback.model --scenario fifo --property ConvergedWhenQuiescent
```

Record the result. Try the same guarantee with a different delivery order.

```sh
target/release/model-workbench check examples/rollback/rollback.model --scenario reorderable --property ConvergedWhenQuiescent
```

```{raw} html
<details><summary>Compare your CLI results</summary>
<p>The FIFO check holds. The reorderable check finds a violation and exits
with code 1. Compare the delivery order in the witness with the order you
saw in the browser.</p></details>
```

For a new problem,
[write a startup rule](tutorial.md) and test it against a dependency graph.

(session-cli)=
## Use this build in other guides

When a guide starts a command with `model-workbench`, use the binary you
just built. From the repository root, put its directory first in the
current terminal session. In Bash or Zsh, run

```sh
export PATH="$PWD/target/release:$PATH"
command -v model-workbench
```

In Fish, run

```fish
set -gx PATH "$PWD/target/release" $PATH
command -v model-workbench
```

Check that the path ends in this checkout’s `target/release/model-workbench`.
Repeat the setup in a new terminal.

## Install the modeling skill

Model Workbench carries a modeling skill for coding agents. It covers
action outcomes, specification quality and evidence for design reviews.
Use these commands to read the main instructions and export the folder.

```sh
target/release/model-workbench skill show
target/release/model-workbench skill write ./model-checking
target/release/model-workbench skill write ./model-checking --check
```

The export works offline. Place the exported folder in your agent's
skills directory according to its installation instructions. The
manifest records the build identity and SHA-256 digests of the files.
Use `--check` after upgrading Workbench. It exits 1 for missing, changed
or stale files and leaves them untouched. Review any edits before
replacing the packaged files with `--force`. Unrelated files stay in
place. The destination's parent must already exist. Give the real
destination path if its usual name includes a symbolic link.

## Understand a result

| Result | Meaning |
| --- | --- |
| Holds | The guarantee holds in the checked scope under its assumptions. |
| Found / instance-found | A reachable state or structural configuration satisfies the query. |
| Violation | A configuration, finite execution or repeating loop violates the property. |
| Unreachable / instance-not-found | No match exists in the checked scope. |
| No admissible configuration | No configuration satisfies the facts and bindings. Check them before drawing a safety conclusion. |
| Cutoff | A resource bound ended exploration; the property remains unresolved. |
| Unsupported / input / evaluation error | The request could not be checked; inspect its diagnostic. |

A structural check can establish absence through a checked contradiction. A behavioral search can establish it by exhausting the reachable states. Changing the number of nodes, capacities, or failure rules asks a different question.

# Model Workbench

Write a small executable model to explore a design before implementing it. The same Rust engine searches configurations, checks safety and progress, and replays witnesses through a CLI, library, and browser WASM interface.

## Start here

- [Getting started](site/docs/getting-started.md) — build the native CLI or open the local browser workbench.
- [Tutorial](site/docs/tutorial.md) — generate a service graph, save it, compare safe and unsafe policies, then replay a failure.
- [Fencing tutorial](site/docs/fencing.md) — delayed writes, handoff, and durable fences across restart.
- [How-to guides](site/docs/how-to.md), [capability reference](site/docs/reference.md), and [architecture](site/docs/architecture.md).
- [Semantics](semantics.md) is the language specification. [Research catalog](docs/research-catalog.md) explains the paper-backed problem choices and future priorities.

Install [Rustup](https://rustup.rs/) and run the following from the repository
root. Cargo selects the toolchain in `rust-toolchain.toml`.

```sh
cargo build --locked --release -p model-workbench-cli
target/release/model-workbench check examples/fair-lock/fair_lock.model --scenario Weak --property BothWaiting
# The same witness as a Mermaid sequence diagram, with the request step drawn from a client to the lock
# (a --diagram-style JSON file puts a whole model into words; see the how-to guide):
target/release/model-workbench check examples/fair-lock/fair_lock.model --scenario Weak --property BothWaiting \
  --mermaid both-waiting.mmd --lane request=Client:Lock
```

Use [Mise](https://mise.jdx.dev/) to install the tools for building and
previewing the complete static site, including the browser engine. Build from
a Git checkout so the generated manifest can record the source revision.

```sh
mise trust ./mise.toml
mise install --locked rust node python uv bun github:wasm-bindgen/wasm-bindgen
mise run site:build
mise run site:serve
```

Open **http://127.0.0.1:8097/**. The browser keeps source and artifacts local, executes checks in a dedicated Worker, and supports configuration pins, finite/lasso witnesses, replay, import/export, and cancellation. The local static site is generated in `target/site`.

## Problems you can explore

| Example | Design question |
| --- | --- |
| [Package installation](examples/pip/packages.model) | Can replacement break an installed dependency? Generate catalogs and compare a guarded policy. |
| [OTA rollback](examples/rollback/rollback.model) | Can message reordering undo the operator’s final intent? |
| [Fair lock](examples/fair-lock/fair_lock.model) | Does mutual exclusion also imply starvation freedom under the chosen fairness? |
| [Retry and acknowledgment](examples/retry-ack/retry_ack.model) | Can one request survive loss and retries without being applied twice? |
| [Startup dependencies](examples/startup/startup.model) | Can every finite dependency DAG start safely and complete under weak fairness? |
| [Rack failover](examples/rack-failover/rack_failover.model) | Do primary and standby placements survive either single-rack outage? |
| [Fencing](examples/fencing/README.md) | After acknowledging a newer fence, can a paused client’s stale write still be accepted? |
| [Flexible Paxos quorum design](examples/flexible-paxos/README.md) | Which cross-phase quorum designs intersect and remain available after one failure? |
| [Two-phase commit](site/docs/two-phase-commit.md) | Can participants disagree if a prepared participant aborts on timeout? |
| [Workshop claims](site/docs/workshop-claims.md) | Can a claim admit a visitor twice or after a session ends? |
| [Durable inbox](site/docs/durable-inbox.md) | Do deduplication and effects survive crashes between commit and acknowledgment for two request identities? |
| [Print Shop](examples/print-shop/README.md) | Can the printer recover an order after a power cut erases its notification? |
| [Photo submission](examples/photo-submission/README.md) | Can a capture-time bookmark skip an earlier photo uploaded after the first scan? |
| [Library enrollment](examples/library-enrollment/README.md) | Can a reader opening the bulletin skip an announcement posted since enrollment? |

The [example catalog](examples/catalog.json) drives both the documentation and browser. Independent finite oracles check package catalogs, startup DAGs, placements, fencing graphs, and exact named quorum sets. The two-phase commit and durable inbox checks also validate counterexample edges and shortest failure distances independently of trace replay. Alloy and Quint hand translations provide additional [reference controls](docs/reference-runs.md). Quorum design checks structural intersection and availability; the 2PC model checks finite decision consistency without claiming crash recovery or termination.

## Capabilities and limits

The DSL includes finite signatures/enums, records, sets, total maps, tuple relations, bounded sequences, functions, quantified constraints, guarded updates, and explicit before/after actions. Queries support structural search, reachability, invariants, and the temporal response fragment `always(P implies eventually(Q))` with weak/strong action fairness.

An exhausted result covers the chosen finite model and assumptions. A cutoff leaves the question unresolved. Temporal checks require bound constants or one pinned configuration. Certified structural representatives carry explicit coverage; their counts are representatives actually checked.

Source is limited to **256 KiB**, configuration and trace artifacts to **16 MiB**, and default search work to **5 million semantic units**. Portable domain bounds also apply. Work units measure semantic operations, not time. The [reference](site/docs/reference.md) explains unsupported cases and coverage precisely.

`--execution auto` constructs uniquely defined initial/successor valuations when conservatively certified, then checks the original relation. `--execution enumerate` retains the exhaustive baseline. The six-client relational lock exhausts **256 states and 1,056 edges in 580,440 work units** with Auto. Repeatable native benchmarks and CPU/heap tools report latency, allocation traffic, live heap, and RSS separately; see [performance](site/docs/performance.md).

## Development and evidence

The workspace separates typed core, syntax, portable facade, CLI, thin WASM binding, native profiling lab, and Leptos presentation. The core retains its narrow dependency boundary; profiler allocators stay in the native lab. The UI talks to the shared JSON gateway and declaration metadata rather than duplicating language rules.

```sh
mise run check-rust
mise run check-python
mise run check-package-search
mise run check-wasm
mise run proof:mutations
mise run check-alloy
mise run check-quint
mise run web:test
mise run site:build
```

Builds inherit the configured compiler cache, including Kache. Clippy has a separate target directory. Proof tooling manages its isolated compiler environment. See [contributing](site/docs/contributing.md) for review and validation boundaries, and [profiling lab](crates/lab/README.md) for capture commands and provenance.

The capacity gate runs on Linux with the locked Chromium and WebKit
versions. Use the [browser setup instructions](crates/web/README.md)
to install the browser binaries. Build the native probe, CLI, and web
bundle from the same clean revision.

```sh
mise run web:build
cargo build --locked --release -p model-workbench-wasm --example capacity_probe
cargo build --locked --release -p model-workbench-cli --bin model-workbench
mise run web:capacity -- release target/web target/release/examples/capacity_probe target/release/model-workbench
```

Use `release` for the limit shared by the editor and parser. The `baseline`
mode qualifies a 4 KiB build and `product` qualifies a 256 KiB build. Run
`stress` with the separate 1 MiB build. The report records
source and executable hashes, exact native/Worker wire parity, CLI
verdicts and work counts, native peak RSS, and each Worker’s WASM
linear-memory high water. Record the checkout revision with the report.
Worker memory measures the WASM module’s linear memory in a fresh
Worker instance. The figure describes the module allocation.

## License

The Model Workbench code and original examples are available under the [Mozilla Public License 2.0](LICENSE). Third-party materials retain their own licenses and notices.

# Contributing

Use the pinned Mise and Rust toolchains. Record the source revision and tool versions with performance profiles.

Run focused tests first, then the applicable repository gates:

```sh
mise run check-rust
mise run check-python
mise run check-python-runtime
mise run check-package-search
mise run proof:verify
mise run proof:mutations
mise run check-wasm
mise run site:check
mise run site:build
mise run web:test
```

Native builds inherit the workstation or runner compiler cache. The isolated Verus gate owns its separate proof-toolchain environment. Do not disable Kache as a blanket workaround without diagnosing the actual failure.

Python tooling uses the Mise-pinned Python, uv, Ruff and ty with the root `pyproject.toml` and `uv.lock`. Run `uv sync --locked` after dependency changes. Ruff checks imports, modern syntax, common bugs and simplifications as well as formatting; ty checks every repository Python module against the installed environment. Shell tasks call standalone typed Python modules instead of embedding uncheckable Python blocks.

`check-python-runtime` separately runs the capture/identity/tooling contracts and imports synthetic profiles using the native Perfetto processor. Install the pinned demangler with `mise install --locked cargo:rustfilt` before running the symbol-resolution tests. The runtime gate verifies conversion semantics that static analysis cannot establish, including ELF page-sharing layouts, image-bias validation, sample units and empty profiles.

The site builds from the checked teaching SVGs and verifies the source and output digests in their manifest. The illustrations were made with SheepText. If you have a compatible renderer, pass its path with `mise run site:diagrams -- --binary PATH` to update the SVGs and manifest. The executable tutorial receipts record the checker results.

For engine or interface changes, explain the contract that changes and include an independent reference or a regression case that exercises it.

## Storage changes

Select the Rust storage mode before elaboration or checked-model construction. Do not add it to wire requests or artifacts. New physical layouts must preserve logical ordering, key evaluation, diagnostics and semantic charges. Carry declared sort metadata into constructors; a set's members cannot establish its universe.

Use property tests for mixed backends, compound ordering, builder failures and malformed public values. Small deterministic fixtures completing within 1,000 work units compare every budget prefix; larger cases use boundary and seeded sampled budgets. The Verus gate imports shared arithmetic predicates from production and the contiguous-row candidate; its mutation gate must reject compiling counterexamples. State explicitly which local contract is proved; do not describe these contracts as a proof of the whole checker. Candidate unit tests use wider physical types than production, so run ordinary-library integration, release-oracle and WASM/browser checks too.

Before enabling a storage class in Auto, retain three interleaved A/B groups of ten repetitions (three for heavy cases), fresh-process RSS, and separate allocator-profile runs. Preserve exact source, binary, features and tool identities. A class needs at least 10% latency or allocation-traffic benefit on two representative workloads and no repeatable regression above 5% in relevant latency or peak/RSS controls. Keep failed classes Generic and record the result.

## Witness diagrams

The Mermaid witness renderer has golden diagrams in `crates/workbench/tests/mermaid.rs` and laws over generated witnesses in `crates/workbench/tests/mermaid_properties.rs`: deterministic output, each step once in order, text that decodes to its input, one verdict, a shaded last step for a finite counterexample, and a loop around a lasso's tail. Each diagram must parse as the subset of Mermaid the renderer emits. After changing the renderer, also render a generated sample with mermaid-cli:

```sh
MMDC=$(command -v mmdc) cargo test -p model-workbench --test mermaid_properties -- --ignored
```

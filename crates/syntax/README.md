# Workbench syntax

The workspace locks the parser revision in Cargo.toml and uses Rust 1.101.0. Earley scans outgoing token edges and uses Leo optimization for eligible strict completion chains. The syntax crate owns the grammar and produces an owned flat arena with UTF-8 spans for the portable Workbench library. The library owns type checking and evaluator integration.

`model.grammar` supplies both Earley paths. The synchronous parser counts the forest before lowering and requires exactly one derivation. The bounded parser prepares the same grammar, recognizes a strict token lattice, and traverses the resulting forest. Its edges absorb trivia to form a continuous byte path from zero to EOF. The syntax tree uses the original lexer spans, including for primed names.

The grammar excludes cycles that consume no tokens because bounded traversal can discard cyclic derivations. Synchronous rejection can identify expected terminals. Bounded rejection points to the next token after the farthest chart position, or to the end of the source. Workbench reports the original token span and leaves the expected terminal list empty. Lexical failures still carry exact spans. The bounded path checks source length before hashing or lexing and reports resource limits separately.

Run from the Workbench root with the pinned Rust toolchain (`rust-toolchain.toml`) selected:

```sh
CARGO_NET_GIT_FETCH_WITH_CLI=true cargo fetch --locked
cargo test --offline --locked -p model-workbench-syntax -- --nocapture
cargo clippy --offline --locked -p model-workbench-syntax --all-targets -- -D warnings
```

In the baseline measurements below, local macOS ARM64 checks passed, including the locked fetch and offline tests with an empty `CARGO_HOME` and separate target directory. All three fixtures and their trivia variants produced the same owned tree in both paths. The baseline used 5,000,000 transitions and 16,384 derivation output entries. The source limit comes from the shared source-limit.bytes file. The syntax suite generates its dense regression just below that limit.

| Fixture | Preparation transitions | Recognition transitions | Traversal transitions |
| --- | ---: | ---: | ---: |
| Fair lock | 6,471 | 1,108,129 | 61,808 |
| Packages | 6,471 | 2,629,704 | 108,494 |
| Rollback | 6,471 | 1,462,758 | 75,985 |

Trivia variants used up to 216 more recognition transitions each. The test with a one-transition recognition cap after preparation returns a typed cutoff on nested input. The fixture profile does not establish general input performance.

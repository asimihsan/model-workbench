# Architecture

The syntax crate owns bounded parsing and UTF-8 spans. The core owns typed finite evaluation, structural search, state exploration, fairness analysis, and original-predicate replay. The facade lowers source and exposes portable reports and artifacts. The CLI owns files; thin WASM bindings own transport.

A native lab calls the production APIs for benchmarks and profiling. Optional observers emit nested phase boundaries; clocks and allocators belong to the native driver. The browser's Leptos UI has no evaluator dependency on its main thread. A module Worker loads the separate engine bundle and calls the shared JSON gateway.

## Conservative execution plans

Checked relations can use a unique-candidate plan only when every next-state variable is defined and all relevant expressions are certified total. Original predicates remain the final acceptance test. Initializers may combine whole-variable equalities and complete quantified map definitions with one [finite choice](reference.md#initialization-reports). Partial operations, dependencies on other next-state values, conflicting definitions, and bounded-analysis exhaustion retain enumeration.

The fairness checker builds the full labeled reachable graph. Production retains the Generic graph/fairness algorithms; private dense candidates preserve action bindings, original enabledness, stuttering semantics, and lasso replay. Partial-order reduction and behavioral symmetry require separate correctness work.

## Evidence boundaries

Static inspection, independent oracle tests, native execution, generated Node WASM, browser execution, profiling, CI, and deployment are distinct evidence. A build or screenshot does not establish model-checker parity. Local browser verification does not establish a public deployment.

## Prepared-document ownership

The stateless `wire::execute_json` API remains available. A `wire::Session` additionally retains one successfully parsed document, keyed by exact source bytes. Repeated describe, check, pinned check and replay requests reuse that syntax tree while elaboration, query execution and budgets remain independent. A changed source evicts the old document before preparation; invalid replacement source leaves the cache empty. Whitespace and CRLF changes count as source changes, preserving artifact identity and byte-span behavior.

The real module Worker owns one WASM `WorkbenchSession`. Cancellation terminates the Worker, dropping its session and search together. Restart creates a fresh session. No global multi-document cache, cross-Worker ownership or cached verdict is introduced.

The built-in grammar has one immutable index of its production strings. Lowering resolves a production ID through that bounded table instead of rescanning grammar lines for each syntax node. This process-wide metadata contains only embedded grammar text, with no model or scope data. Prepared-document checks still perform their own lowering and validation.

## Values and allocation policy

State-variable environments use indexed slices. Core `Value` is an opaque logical value with borrowed and owned collection views. Its physical representation can use ordered trees, complete map slots or set bits. Equality, ordering, hashing, reports and artifact serialization depend on logical contents. Empty collections compare by contents across declared domains. Scalar values do not carry an inline collection-layout payload.

A search stores each distinct value once and records a visited state as one 32-bit number per variable (`crates/core/src/search/states.rs`). A transition usually changes a few variables, so the states of a search share most of their values. The checker rebuilds a state before evaluating it. Parent links and temporal graph edges share one copy of each action and its parameter values.

Value and state tables compare whole entries after a hash match, so a hash collision cannot merge two states. Equality is logical: a value has the same number in tree and dense storage. If a search runs out of numbers, it stops with `StateLimit` and gives no verdict. The numbers are private to one search and do not appear in reports or artifacts.

`CheckedModel::run` in the core library still returns every visited state as complete values, so its report needs about as much memory as one full copy. The command line does not use it.

Evaluator ingress copies Bool, Atom and Nat values directly through a private scalar view; atom names retain their existing immutable Arc sharing. Scalars cannot contain a dense collection, so they need neither a heap-capable collection clone nor storage coercion. They still incur the same expression and node charges. Collection results retain the ordinary clone, packing and Generic-conversion paths.

Membership can borrow a set held directly in an immutable constant, current-state or next-state slot. It evaluates the member first, then retains the original Read charge and full set-node accounting before lookup. This removes temporary tree allocation without reducing semantic work. Sequences, binding slots and other collection expressions keep their ordinary evaluation path; invalid slots and type errors keep their existing priority.

Map lookup and fixed record-field projection can also borrow direct reads. They still account for the entire source container before selecting a result. Their shared result boundary copies or clones only the selected value, accounts for it once and recursively converts that result when Generic mode requires it. A record's unselected siblings therefore need no temporary copies, but their logical nodes still count toward work and materialization limits.

`StorageMode` is selected before elaboration and checked-model construction. Rust callers and the diagnostic lab can choose `Auto` or the tree-backed `Generic` reference. Changing mode requires rebuilding. Production CLI arguments, browser controls, wire requests and saved artifacts do not expose a storage choice.

Candidate dense maps share immutable canonical key tables; compound keys use binary search, while compatible scalar domains use checked direct indices. Builders track occupancy privately and publish dense maps only after complete coverage. Missing, unexpected or invalid public keys retain Generic behavior. The private set candidate can choose bits at completed-operation boundaries for small or sufficiently dense declared universes. Production Auto currently retains Generic set values because the measured small-set workloads regress. Set-valued map keys still use canonical map layouts. Membership never defines a collection's complete universe.

Production state-map construction receives key sorts directly, and state decoding/literals receive complete sorts; configuration axes and constant bindings retain Generic storage after their conversion path failed qualification. It does not prepare per-expression runtime type frames.

The private set candidate retains bounded runtime type metadata because a set result cannot reveal its complete universe. That inference framework is compiled only in core unit tests: production's private runtime-frame abstraction is zero-sized, with a compile-time size assertion. Candidate unit tests retain boxed optional frames. Integration, release-oracle and WASM/browser checks exercise the ordinary production build separately. Existing Generic maps may stay Generic when forwarded or updated; backend choice remains invisible.

Layout construction is execution-local and separate from semantic work. It is bounded by 4,096 keys per universe, 16,384 retained logical key nodes and 65,536 physical decoding steps. Failed attempts retain their spent preparation budget, release temporary tables and fall back without a new query error. Layout identity is invisible to logical values. Shared packing certificates avoid revalidating unchanged dense maps; an update preserves a certificate only when its replacement independently satisfies the certified storage requirements.

Temporal candidates use checked graph/rule IDs, contiguous edge rows, sorted component membership and reusable touched traversal tables. Fairness rows choose sparse IDs, an inline word, or packed bits according to physical byte cost. Original edge occurrences still incur their original charges before deduplication.

These unqualified storage variants and their scratch allocation are compiled only in core unit tests; production wrappers retain only their standard tree, hash or nested-vector representation and direct iterators. Dense set variants follow the same test-only boundary. Public logical collection APIs and set-valued dense-map keys remain available in production. Traversal order, local edge ordinals and witness selection remain compatibility requirements. Generic algorithms and frozen pre-migration artifacts provide independent controls.

Each storage class must qualify before promotion: at least 10% latency or allocation-traffic benefit on two representative workloads, without a repeatable regression above 5% in relevant latency or peak/RSS controls. Candidate implementation and passing logical tests alone do not establish qualification. Owned buffers remain the default. The separate sharing experiment helps read-heavy traces but regresses update-heavy latency and traffic; it does not justify evaluator adoption.

The generic bounded Earley parser grows recognition storage fallibly on demand. Logical chart, edge, forest and transition caps remain unchanged. This allocation policy lives in the upstream parser, independent of Workbench syntax or model domains.

## Storage verification

Property-based tests compare logical values across tree and dense backends, including ordering, hash input bytes, nested collections and invalid public inputs. Evaluator properties also compare errors and semantic work at every budget prefix for small fixtures. These checks catch changes to the point at which an operation stops, even when both unrestricted executions return the same value. Temporal properties compare complete labeled graphs and witnesses with the reference algorithms; frozen pre-migration binaries and artifact strings provide a control outside both new backends.

Verus verifies the contiguous-row candidate's shared cursor admission predicate and checked advance arithmetic, alongside the meter, exhaustion, fairness, queue and fact-memo contracts used by production. Compiling mutations must fail verification, demonstrating that the contracts detect the targeted arithmetic defects. The cursor candidate is retained in tests after its storage class failed performance qualification. These proofs do not establish correctness of the complete graph builder, dense-value implementation or temporal algorithm. Those larger behaviors require differential execution, independent oracles and replay checks alongside the narrow proofs.

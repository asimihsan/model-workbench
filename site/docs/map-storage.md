# Dense storage for total maps

## Decision

Dense arrays specialize total maps whose keys belong to a fixed finite domain. These keys never disappear or reuse storage during a run, so a checked index into a contiguous values buffer is sufficient. Atom and enum keys permit direct indexing; compound keys use a canonical key table.

The staged implementation now provides storage-neutral values, bounded shared key layouts, transactional dense-map construction and a private adaptive-set candidate. Production Auto keeps set values Generic after the candidate failed the latency criterion; set-valued map keys remain supported. The diagnostic Rust and lab controls retain `Generic` as a reference. The implementation also supports canonical compound-key tables, rather than interpreting domain-enumeration ordinals as logical order. See [architecture](architecture.md) for the ownership and accounting boundaries.

Promotion to `Auto` is a separate measurement decision for each storage class. Correctness tests and the historical primitive microbenchmark below establish different things; neither substitutes for application-level latency, allocation traffic and peak/RSS qualification.

The measured build qualifies the scoped map policy. All 312 native cases across 36 workloads preserve semantic results and meet the latency/RSS limits; actual Chromium and WebKit Worker comparisons also pass. Separate allocator captures show more than 10% less allocation traffic on both Lock6 and 2PC4 against same-source Generic storage. The measurements cover the enabled dense-map class. See [performance evidence](performance.md).

## Which maps already use slots?

The checker already evaluates a state as `Vec<Value>` (`crates/core/src/search.rs`); [visited states are stored more compactly](architecture.md). Constants, current-state variables, next-state variables, and bound variables use indexed slots through `Read::Constant`, `Current`, `Next`, and `Binding`; `Context::read` selects a slice and checks an index. Replacing those arrays with a slot-map library would add machinery without removing the allocation hotspot.

The specialization is **inside a modeled value**. `Value::Map(BTreeMap<Value, Value>)` remains a logical conversion constructor; callers inspect an opaque value through borrowed collection views. For example, `phase: TotalMap<Client, Phase>` is one state slot containing a map from clients to phases.

For three clients, the representation can be read as two parallel tables:

```text
canonical keys: [Client[0], Client[1], Client[2]]  # shared checked domain
phase values:  [Idle,      Waiting,   Done]       # owned dense buffer
```

A lookup first checks that the key belongs to the declared `Client` sort, then uses its checked index to select a phase. An update changes that slot. Iteration still produces logical key/value pairs in canonical order. The key table is shared across maps; each map owns its values. Compound keys use their canonical table rather than assuming enumeration ordinals have the same ordering as logical values.

## Historical primitive experiment

The std-only prototype is `crates/lab/examples/map_layout.rs`. It compares `BTreeMap<usize, u64>` with `Vec<u64>` for identical fixed ordinal keys and values. It checks every key, then checks the checksum of every timed query sequence. Nine samples each execute 200,000 lookups; `black_box` obscures keys, containers, and results. The clone variants include cloning and dropping the entire container per lookup. Containers are constructed before timing and repeatedly reused; this is a warm native microbenchmark.

One ARM64 macOS run with Rust 1.98.1, `rustc -O`, measured:

| Keys | Tree, clone then lookup | Tree, borrowed lookup | Dense, clone then lookup | Dense, borrowed lookup |
| --- | ---: | ---: | ---: | ---: |
| 2 | 35.63 ns | 1.71 ns | 25.94 ns | 1.07 ns |
| 8 | 52.29 ns | 3.52 ns | 24.96 ns | 1.06 ns |
| 64 | 325.90 ns | 6.25 ns | 40.85 ns | 1.07 ns |

These are median elapsed **nanoseconds per lookup**, including key selection and checksum overhead. They are not CPU cycles, Workbench semantic work, or end-to-end check latency. Primitive keys and values omit recursive `Value` behavior, scope checks, artifacts, graph storage, and accounting. The 64-key case is synthetic; it does not establish that unrestricted enumeration of the corresponding DSL map domain fits current limits. The dense value buffer alone has `8 × keys` bytes here; this experiment does not measure total allocator or process memory.

The largest immediate difference is avoiding the clone. Dense lookup provides an additional narrower improvement, while dense cloning still performs ownership work. The result supports the direction, but does not justify promising a model-checking speedup from this table alone. Raw samples and binary/source hashes are retained under `target/bench/dense-layout-20261107/`.

Reproduce without touching Cargo dependency pins:

```sh
mkdir -p target/bench/dense-layout
mise exec -- rustc --edition=2024 -O -D warnings crates/lab/examples/map_layout.rs -o target/bench/dense-layout/map_layout
target/bench/dense-layout/map_layout > target/bench/dense-layout/receipt.json
```

## Compatibility contracts

1. **Typed ordinal ownership.** Validate the atom's signature/enum identity and ordinal range, not just `values[index]`. Two different key sorts with ordinal zero are not interchangeable. Preserve empty-domain maps and total coverage. A fixed-size `Vec<Value>` or shared immutable buffer can work; holes and generation counters are not needed.
2. **Compound keys and ordering.** The DSL also supports finite record, set, sequence, and map key sorts. Generic keys need a checked rank function or a fallback. Domain enumeration order is not universally the same as `Value`'s tree order: set bit-mask ordinals and lexicographic set ordering can differ. Start with atom keys rather than accidentally changing generic iteration or search order.
3. **Equality and hashing.** Dense and generic encodings of the same logical map must compare and hash identically, or every construction path must normalize to one encoding. Adding an enum variant while retaining derived equality/hash/order would make representation differences observable. Key-domain identity belongs in the representation; equal value buffers under different key domains are not equal maps.
4. **Artifacts and witnesses.** Keep the existing logical key/value JSON format and named-key canonical ordering. Saved instances, source-bound traces, pinned configurations, replay, and native/WASM results must remain compatible. An internal slot is not a portable atom identity. Preserve deterministic state discovery and witness selection where required.
5. **Resource accounting.** A logical map contains its keys as well as its values even when keys are implicit in storage. Existing `account_nodes` charges a map node, every key node, and every value node. Dense storage must preserve those charges, materialization limits, diagnostics, and cutoff order. Borrowed lookup currently retains full-map accounting, so the production path still has linear accounting work; the prototype does not measure that cost.
6. **Updates and sharing.** Contiguous storage improves locality and the cost of cloning a small map, but `put` and state retention still need clear ownership semantics. Evaluate immutable sharing/copy-on-write separately from array indexing. Sharing a large buffer can help reads yet make updates copy the full buffer.

## Promotion acceptance

Keep an explicit Generic reference control and independent frozen pre-migration artifacts. Compare full graph and named-edge sets, witnesses and replay, saved artifacts, equality/hash behavior, empty and differently named scopes, malformed keys, and work cutoffs. Measure CPU, allocation traffic, and peak heap on lock, 2PC, and durable-inbox models after the borrowed-lookup change. Advance the specialization only if it gives a useful application-level improvement without weakening accounting or portability.

## Ownership experiment boundary

The production dense buffers remain owned. Both synthetic and actual-`Value` experiments compared owned and immutable shared buffers using identical snapshot/update traces. Read-heavy sharing can avoid copies, while a retained snapshot forces copy-on-write on updates. The actual-value experiment below rejects sharing because update-heavy workloads regress. Payload accounting, actual allocator traffic, live heap and whole-process RSS are different measurements and are labeled separately.

## Rust callers

`Value` exposes logical constructors and views. `ValueRef` borrows contents; `ValueKind` transfers ownership. `MapRef`, `MapValue`, `SetRef` and `SetValue` are public core types, so callers can name collection views without depending on private storage variants. For example, a lookup borrows the map and clones only the selected result:

```rust
use model_workbench_core::{Value, ValueRef};

fn selected(value: &Value, key: &Value) -> Option<Value> {
    match value.kind() {
        ValueRef::Map(entries) => entries.get(key).cloned(),
        _ => None,
    }
}
```

The standard-tree constructors remain available for integration with existing Rust data. Converting an owned Generic set back to a standard tree moves its original tree; only a dense set needs rebuilding. Storage policy governs new conversions, while logical operations accept existing mixed backends. Production map specialization uses explicit key sorts at constructors, full sorts at decoding and literal boundaries, and the existing domain for updates. An already Generic map supplied externally, or nested inside a forwarded record/sequence, may remain Generic; Auto is an optimization choice, not a canonical-representation requirement.

## What is enabled

Eligibility is scoped to the measured path, not just the Rust key type. State-variable decoding, direct map constructors and typed literals can use dense maps with at least three keys. Zero-, one- and two-key maps retain Generic storage pending separate qualification, including Boolean-key maps. The candidate tests retain their checked direct-index implementation. Configuration axes and constant bindings retain their existing Generic values: conversion there regressed package and rack workloads. Existing mixed values remain valid; Auto does not promise a canonical physical encoding.

Production set values retain trees. Compact relation and temporal alternatives remain private candidates because their independent measurements did not meet the promotion threshold. Checked graph/rule IDs and logical compatibility remain in use. The candidate tests continue to exercise bitsets, observed-vertex adjacency, contiguous graph rows and touched scratch explicitly.

## Actual-value sharing result

A separate standalone experiment also uses the real core `Value` type, with phase atoms in owned `Box<[Value]>` and shared `Arc<[Value]>` buffers. It preserves identical snapshot operations and checksums at widths 4, 6 and 64. Three interleaved groups of ten system-allocator traces are separate from twelve DHAT captures and thirty-six fresh-process RSS samples.

Sharing reduced read-heavy latency by roughly 59%, 69% and 96%. Update-heavy latency increased by about 64%, 53% and 12% in every group; update allocation traffic increased by 12.5%, 8.3% and 0.8%. The owned buffers therefore remain. These are actual-value **buffer-only** measurements, excluding the evaluator, parser, key-domain metadata and the rest of a map object. They establish a failed sharing increment, not an application speedup.

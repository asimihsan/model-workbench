# Performance and profiling

Measure the question you are asking. Work units bound semantic operations and enable reproducible cutoffs; they are not CPU instructions or milliseconds. State counts can be summed across generated configurations. A small reachable graph may still be expensive if every successor is found by valuation enumeration.

## Qualified map storage measurements

The frozen build used for these measurements qualified the scoped dense-map policy. New maps with at least three keys may use arrays at dynamic decoding, direct constructors and typed literals. Constant/configuration axes, smaller maps, sets, compact relations and temporal storage retain Generic implementations. The qualification included native, release-oracle, Python, Node/WASM, browser, site and proof checks.

The complete native comparison contains **312 cases across 36 workloads**: 32 frozen-baseline-compatible families plus four added cohorts, three rotated interleaved groups, ten repetitions per case (heavy cases three), and three fresh RSS processes per case. Results, logical work, graph counts and replay fingerprints agree. The largest workload median latency ratio versus the frozen baseline is **1.003960** (+0.40%); the largest workload median RSS ratio is **1.033254** (+3.33%, startup DAGs). These are workload medians, not upper bounds on every individual sample.

Representative prepared-query elapsed medians on the measured ARM64 Mac, in milliseconds:

| Workload | Frozen baseline | Same-source Generic | Auto |
| --- | ---: | ---: | ---: |
| Lock6 | 4.011 | 4.187 | 3.375 |
| Two-phase commit, four participants | 16.438 | 16.962 | 15.409 |
| Durable inbox | 0.583 | 0.468 | 0.458 |
| Archived file-sharing workload | 3.946 | 3.685 | 3.763 |

The full baseline comparison includes improvements besides arrays: scalar copies, borrowed projections/membership and a cached grammar-production index. The index avoids repeatedly scanning grammar lines during lowering; its benefit is separate from storage specialization. Same-source Auto/Generic comparisons isolate the enabled storage policy more closely. Semantic work and cutoff behavior remain unchanged.

Six fresh-process DHAT captures independently establish the map-class allocation benefit:

| Actual allocator quantity, bytes | Lock6 Generic | Lock6 Auto | 2PC4 Generic | 2PC4 Auto |
| --- | ---: | ---: | ---: | ---: |
| Whole-query allocation traffic | 10,633,063 | 8,572,015 | 36,484,493 | 26,880,165 |
| Global peak live heap | 2,792,356 | 2,792,356 | 5,435,691 | 3,886,260 |

Traffic falls **19.38%** and **26.32%** against same-source Generic, exceeding the 10% criterion on two representative workloads. Against the frozen baseline, 2PC4 peak live heap falls **28.48%**; Lock6's peak remains preparation-dominated. Preparation traffic is byte-identical across the controls. DHAT elapsed times are instrumentation overhead and are excluded from latency acceptance. Peak live heap measures live allocator bytes; RSS includes pages, allocator metadata and the rest of the process.

Actual production Worker round trips were measured in both Chromium and WebKit. Each query uses three paired interleaved groups of ten batches, with 25 serial requests per batch. Every response matches the frozen baseline. Median paired candidate/baseline ratios are:

| Query | Chromium | WebKit |
| --- | ---: | ---: |
| Lock6 | 0.861 | 0.899 |
| 2PC4 | 0.954 | 0.995 |
| Archived file-sharing workload | 0.935 | 0.987 |

All paired groups are within the 5% regression limit. These elapsed milliseconds per request include transport, JSON and prepared WASM checking; they exclude first WASM startup and preparation. Batches amortize coarse timer rounding without replacing the real Worker path.

The authoritative final window records Chromium **153.0.8010.12**, WebKit **26.6**, Playwright **1.63.0** and Node **24.21.0**. Served Worker JavaScript, engine JavaScript and WASM hashes are verified before and after timing, together with harness hashes. Candidate WASM SHA256 is `6d8cb2b0b9c95b6b4b29c89592323df532a6260e8842622135b7810efc65f3f7`; baseline WASM is `ce6d853161f1b577acd0a4bbe01e848506194fb6f9d66325095e28fcb4dcf7cc`. Earlier browser windows remain historical controls.

The final policy keeps unqualified small maps and other storage classes Generic, and owned buffers remain after the actual-value Arc/COW experiment failed update-heavy acceptance. See [map storage](map-storage.md) for the representation and ownership explanation.

These historical runs used the following binaries. The system binary SHA256 is `5307a5a6441830135cac8688558e997286b34a5c2b1b0e75dc13c8c3848f8ee6`; the separate DHAT binary is `fef628462df82e9fd1718e1dad21369686a12e47d831bb6b203b8164d0732ab4`. Both execute product-source digest `527dcc936d426d27de78d9739e175a8538b7947d20ae1ed042d4267ca348ae07` with Rust 1.98.1.

## Repeatable measurements

```sh
mise run bench:quick
mise run bench:scale
mise run profile:cpu -- lock6-relational
mise run profile:mem -- lock6-relational
mise run profile:jemalloc -- lock6-relational
```

Release benchmarks separate fresh preparation from repeated checks on a prepared document. Fresh child processes isolate peak RSS. Instrumented profiles identify attribution and allocation behavior; uninstrumented release runs remain latency evidence.

## What the optimization changed

An explicit before/after action can describe exactly one next-state map, yet a generic checker can discover that map by trying every possible valuation. The optimized path recognizes a conservatively certified unique assignment, constructs that candidate, and evaluates the original predicate on it. Other relations retain exhaustive enumeration. This removes rejected candidates; it does not remove allowed executions.

On the local ARM64 Mac, Rust 1.98.1 release binary `64d6bd1ff94183b4` checked the same six-client relational lock in both modes. A 200-million-work limit allowed enumeration to finish. Both exhausted **256 reachable states and 1,056 named edges**.

| Measurement | Auto | Enumerate |
| --- | ---: | ---: |
| Semantic work | 580,440 | 105,140,493 |
| Prepared-document median, 10 repetitions | 5.87 ms | 1,374.24 ms |
| Observed range | 5.78 to 6.04 ms | 1,360.16 to 1,451.12 ms |
| Fresh process peak RSS, three samples | 12.39 to 12.47 MB | 12.48 to 12.66 MB |
| Allocation traffic, separate DHAT run | 32.68 MB | 4,432.10 MB |
| Allocation blocks, separate DHAT run | 41,760 | 9,589,272 |
| Peak live heap, separate DHAT run | 14.35 MB | 14.35 MB |

Here MB means decimal bytes divided by one million. The roughly 234-fold latency reduction is specific to this workload, machine and prepared-document measurement. Preparation is excluded from that latency figure. DHAT includes preparation and one full check; its instrumented runtime is not used for the latency comparison. Both heap modes used the same frozen DHAT binary and completed the same graph.

Less allocation traffic did **not** reduce the measured live-heap peak. Preparation can dominate that peak, and RSS includes more than live Rust allocations. This is why a single “memory usage” number would hide the result.

## Scaling and legitimate cutoffs

At the ordinary five-million-work cap, the relational lock behaves as follows. These shorter scale runs use three prepared repetitions per case.

| Clients | Auto result | Enumerate result |
| --- | --- | --- |
| 2 | Holds, 8 states / 14 edges, 0.12 ms | Holds, same graph, 0.19 ms |
| 4 | Holds, 48 / 144, 0.62 ms | Holds, same graph, 13.52 ms |
| 6 | Holds, 256 / 1,056, 6.04 ms | Cutoff, 53 / 84, 67.86 ms |
| 8 | Cutoff, 1,265 / 6,292, 50.22 ms | Cutoff, 17 / 16, 78.65 ms |

The cutoff timings describe time to stop, not time to prove the invariant. The eight-client guarded-update model does finish in Auto: 1,280 states / 6,656 edges and 4,880,711 work units. That is a separate source form with cheaper transition evaluation; it does not turn the incomplete eight-client relational run into a completed check.

## Memory for visited states

A search used to hold every visited state twice: in discovery order and as a key of its lookup table. In a model with 57 variables, that took about 22 KB per state. A limit of 4 GB was reached after about 180,000 states. A counting allocator attributed 99% of the live heap of an invariant search to those two copies. That search had 91,388 states, but no variable had more than 19 distinct values.

The search now stores each distinct value once, and a state as one 32-bit number per variable. Verdicts, state and edge counts, work, cutoffs, traces and printed output are identical.

| Search | Peak before | Peak after |
| --- | ---: | ---: |
| 57 variables, 91,388 states | 2,079 MB | 41 MB |
| 57 variables, temporal check, 63,065 states | 1,499 MB | 65 MB |
| Two-phase commit, six participants, 50,816 states | 133 MB | 12 MB |
| One queue of up to ten items, 88,573 states | 106 MB | 53 MB |
| One map with 16 keys, 65,536 states | 94 MB | 58 MB |

These are median peak RSS values of three fresh processes on an ARM64 Mac, built with Rust 1.100.1. The baseline is revision `8d47f6f8`. They include the parser and type checker, which alone need about 35 MB for the 57-variable model. That model is not in this repository. The two-phase commit row changes `exactly 2` to `exactly 6` in the `Safe` scenario of the example. The queue and the map are unfavorable shapes: each is its model's only variable, and its value is different in every state.

The 57-variable searches take 14% to 18% less processor time, because copying states had a cost too. Across the lab's 37 workloads, the ratio of new to old time runs from 0.84 to 1.14, with a median of 0.99. The slowest is `set-toggle4`. With 1,200 samples its ratio was 1.11, which is 3 microseconds.

Three artificial shapes are clearly slower:

- With three million atoms as the only variable and no transitions, a search takes 1.7 times as long and uses 70% of the memory. Each value goes through two tables and is never shared, which costs 0.17 microseconds more per state.
- With 200,000 instances of one state each, a search takes 1.35 times as long. Each instance starts with an empty value table, which costs 0.06 microseconds.
- A temporal check reads every state once for each response binding. If a large map changes in every state, each of these reads copies it, which costs 0.25 microseconds. With 1,024 states, 64 bindings take 1.5 times as long and 512 take 4.7 times as long.

Storing a variable of the first shape directly would need a second state format and a rule that chooses it from the values seen so far. The queue above also has a new value in every state, and it is no slower than before, because its actions take most of the time.

Other designs were considered:

- One copy of each state with a table of hashes removes only half of the memory.
- The ordinal of each value in its domain needs no value table, but it requires an exact inverse of decoding, and every read would build the value again from its parts.
- Numbers of 8 or 16 bits would make the rows smaller again, at the price of several row formats.

## Distinct memory measurements

DHAT reports allocation traffic and peak live heap. Jemalloc checkpoint profiles estimate sampled live bytes and can miss allocations freed between checkpoints. Process peak RSS includes memory beyond the Rust heap and is a lifetime high-water mark. Receipts label these measurements separately.

### Keep the heap collector outside the measured heap

The target writes raw `heap-*.jeheap` dumps, including its Linux memory mappings. Only after the target exits does the controller convert these into pprof. Offline `addr2line` resolves addresses against the retained binary, after checking its SHA-256 and recording its ELF build ID. Recorded mappings and ELF load segments determine address translation; the converter's own process layout is irrelevant. System-library frames remain unresolved rather than being guessed from different libraries.

This separation matters. The earlier Linux captures converted profiles inside the target. Their completed estimates of roughly 45 MB and 42 MB mostly measured retained backtrace/addr2line/Gimli symbolization caches. Those historical profiles establish that checkpoint import works, but their completed totals must not be treated as application heap usage or a memory improvement. The separate DHAT measurements above are unaffected by that mechanism.

On Linux, `mise run profile:jemalloc -- heap-control` writes two adjacent raw checkpoints with no modeled workload between them. A known 2 MiB allocation predates both checkpoints and remains live, making a decoded nonempty sample population observable. This is a collector control, not an application benchmark. Compare their estimates and allocation ownership after offline conversion to detect profiler-induced retained growth. Both ordinary capture and control avoid resetting jemalloc profiling, which would discard prior attribution.

An actual isolated Linux ARM64 control produced byte-for-byte identical before/after raw dumps, each retaining the 2,097,152-byte baseline sample. Matched lock6 captures completed the same 256-state/1,056-edge graph and imported eight checkpoints per mode after offline conversion. With `--heap-sample-log2 14` (16,384 bytes between allocation samples on average), completed estimates were 264,869 bytes and 215,962 bytes, each from three stack samples.

These sparse estimates establish successful attribution without the former tens-of-MB symbolizer population; they do not establish a fine-grained memory ranking between execution modes. A preceding enumeration attempt at the default rate of 17 had no retained live samples and failed the attribution gate, rather than pretending that the application used zero memory.

## Profiling environments

CPU profiling uses **CPU Profiler** in Instruments on macOS, or perf on a qualified Linux host. The CPU Profiler template records cycle-weighted samples. A Time Profiler attempt initially failed before target execution; after developer authorization was enabled, its target ran but recording finalization hung. CPU Profiler then recorded and exported the same target successfully. The exact Time Profiler failure remains unresolved. This is a template/recording-path limitation observed here, not evidence that Instruments is generally unavailable.

The explicit macOS `sample` backend also retains a real callgraph and matching symbol identities. Its weights are periodic thread-stack observations, not cycles. Linux jemalloc and perf require Linux; unavailable environments remain separate incomplete evidence. No profiling task changes machine security settings.

## Analyze a retained capture with Perfetto

Python 3.15.3, uv, Ruff and ty are pinned in Mise. A single root `uv.lock` pins documentation and Perfetto dependencies. The Perfetto 0.59.1 Python package fetches its version-matched native Trace Processor with a checked SHA-256 on first use.

```sh
mise install --locked python uv ruff ty
uv sync --locked
mise run profile:cpu -- lock6-relational --duration 30
mise run profile:perfetto -- target/profile/cpu/CAPTURE
mise run check-python
```

Replace `CAPTURE` with the directory printed by the capture task. Analysis verifies the retained binary/dSYM and raw input hashes, resolves only matching image identities, then imports a derived CPU XML locally. It writes reproducible SQL and a JSON summary beside that capture. An actual optimized capture imported **94,192** stack observations with no importer errors and conserved every XML row.

Perfetto's native Instruments importer in the pinned version preserves stacks and timestamps but discards `cycle-weight` values. Its report therefore labels counts as **sample observations**. The original cycle-weighted folded stacks, flamegraph and hotspot report remain authoritative for cycle attribution. A mismatched system-library UUID remains unresolved rather than receiving a guessed symbol. No profile is uploaded by these tasks.

The same command accepts a completed Linux jemalloc capture directory. Perfetto imports its retained pprof checkpoints directly and queries the `inuse_space` metric in bytes. Ordinary captures retain all **eight phase checkpoints**.

These are sampled estimates of live allocations at specific observation points. They are not allocation traffic, an exact peak, or process RSS. Inclusive application-stack rows overlap, so their byte totals must not be added together. The unrestricted `heap-owners.sql` report includes every named function, including collector and library code; inspect it alongside the application-only view to avoid hiding profiler overhead behind an application filter.

The [official Perfetto format guide](https://perfetto.dev/docs/getting-started/other-formats#macos-instruments-format-xml-export) documents the CPU XML import; the [Python API](https://perfetto.dev/docs/analysis/trace-processor-python) supplies local SQL analysis. [Axiom's xcprof](https://github.com/CharlesWiltgen/Axiom/tree/main/tools/xcprof) was a useful primary implementation reference for choosing CPU Profiler and handling launch cleanup. Its source was inspected; this repository does not require that wrapper.

## Interpreting earlier captures

The successor optimization exposes preparation and original-expression evaluation more clearly. The final CPU capture includes preparation on every iteration, so parser cost there must not be attributed to a prepared check. Inspect preparation's allocation peak before promising lower resident memory. For execution scaling, use the eight-client cutoff to decide whether further expression work, graph storage, or a separately justified reduction is the next useful change. Keep the enumerator as the equivalence baseline for every optimization.

Receipts retain exact binary/source/symbol identity, workload options, semantic outcomes, feature/allocator/tool versions, raw artifacts, and completeness. The implementation ledger retains the current before/after measurements and independent review history.

## Earlier preparation and borrowed-lookup measurements

The earlier preparation build used the parser's fallible on-demand reservation and borrowed direct map reads during lookup. It preserved hard parser caps and the evaluator's logical node accounting. A frozen release binary (`f18e857db79561b4`, product-source digest `697c4de523cb263f5`) was compared with the earlier frozen binary (`64d6bd1ff94183b4`) on the same ARM64 Mac and Rust 1.98.1. Both modes still exhaust the identical lock6 source, graph, and semantic work at a 200-million-work limit.

| Lock6 measurement | Earlier binary, rerun | Follow-up binary |
| --- | ---: | ---: |
| Auto prepared median, 10 repetitions | 6.36 ms | 4.17 ms |
| Enumerate prepared median, 10 repetitions | 1,415.33 ms | 1,095.84 ms |
| Auto semantic work | 580,440 | 580,440 |
| Enumerate semantic work | 105,140,493 | 105,140,493 |
| Auto fresh-process peak RSS, three samples | 12.47 to 12.57 MB | 7.83 to 8.22 MB |
| Auto allocation traffic, separate DHAT run | 32.68 MB | 10.63 MB |
| Auto peak live heap, separate DHAT run | 14.35 MB | 2.79 MB |

Prepared Auto latency improved about 1.53-fold in these runs; DHAT Auto traffic fell about 67.5%, and peak live heap fell about 80.5%. The earlier DHAT numbers are retained historical captures, rather than a new rerun of that instrumented binary. Timing, traffic, and peak each have their own matched measurements and must not be combined into a universal speedup. The new peak still occurs during parsing: 2,777,424 of 2,792,356 peak-live bytes belong to parser stacks. Dynamic reservations reduce the peak substantially without making it disappear.

The matched follow-up DHAT Enumerate run also completes the full graph: 2,119.74 MB of traffic and the same 2.79 MB peak, compared with the earlier capture's 4,432.10 MB and 14.35 MB. Its traffic falls about 52.2%. Both new heap modes use binary `46d7f825481a0cbb` and the same product-source digest as the release measurements. DHAT instrumentation makes these runs unsuitable as latency benchmarks.

A separate 100-iteration control measured current prepared-document checks at 4.30 ms versus 11.94 ms when each iteration reparses; the earlier binary's fresh-document median was 12.96 ms. Thus the fresh-document path improved much less than the prepared query path. The browser's bounded document reuse avoids repeated preparation, but this native ratio does not establish browser latency; the actual Worker path has separate correctness and runtime checks.

A new 30-second CPU Profiler capture (`b61533943b4c14b3`, same product-source digest) completes 2,573 fresh-document iterations. Parser stacks account for 62.4% of its cycle weight; phase clocks average 7.33 ms parsing and 4.06 ms successor analysis per iteration. The leading leaf remains Earley recognition, while logical `account_nodes` is 8.8% of cycle weight and direct tree lookup is 1.6%. These observations support reusing preparation and investigating remaining expression/accounting costs before promising gains from a different map layout. Phase clocks and cycle-weighted attribution are instrumented evidence, distinct from the release timings above.

The same release binary also checks three practical workloads. These are prepared-document medians from ten repetitions; each complete graph is checked against the workload's expected counts.

| Workload and property | States | Named edges | Semantic work | Median |
| --- | ---: | ---: | ---: | ---: |
| Two-phase commit, four participants, consistency | 1,568 | 7,393 | 1,343,228 | 19.18 ms |
| Durable inbox, two identities, at-most-once effect | 60 | 176 | 19,439 | 0.62 ms |
| Archived file-sharing workload, two files/tokens, single use | 500 | 1,652 | 187,814 | 4.19 ms |

These timings cover the selected safety properties, not every query or a proof for unbounded deployments. The inbox graph models its declared crash/commit/ACK boundaries; it does not infer real disk durability. Raw release controls, source hashes, and fresh-process samples are retained under `target/bench/final-preparation-20261107/`.

### Real browser session measurements

The production module Worker was measured in Chromium and WebKit with the same six-client lock check (256 states / 1,056 named edges), after excluding initial WASM startup. Thirty repeated-source requests reused the prepared document; thirty fresh-source requests added a distinct comment to force invalidation without changing model behavior. Median Worker round-trip times were **5.45 ms cached versus 16.4 ms fresh** in Chromium, and **5 ms versus 14 ms** in WebKit.

These include transport, JSON and WASM checking. They are local observations without a performance threshold assertion, not a browser-wide guarantee. The ordered cached/fresh groups can still reflect warmup or background activity.

Raw samples are attached to the browser tests as `target/browser-artifacts/*/prepared-worker.json`. All 71 native fixtures also passed through one persistent Worker session, including repeated queries and source changes. Cancellation/restart and CRLF artifact identity retain their existing real-browser checks.

For the array-versus-tree question, see the [dense total-map decision](map-storage.md). Variable environments already use indexed slices; the qualified specialization is the ordered map inside a modeled value. Its primitive lookup microbenchmark does not include recursive node accounting or complete checking.

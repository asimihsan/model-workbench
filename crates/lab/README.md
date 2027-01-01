# Native measurement lab

The lab runs checked `.model` source through the same preparation, checking, configuration, and replay APIs as the CLI and WASM gateway. It does not implement a second evaluator.

```sh
mise run bench:quick
mise run bench:scale
cargo run --release --locked -p model-workbench-lab -- list
cargo run --release --locked -p model-workbench-lab -- run packages3 --repeat 10 --rss-samples 3 --out target/bench/packages3.json
```

`run` launches one fresh child for each RSS sample, then a separate child for repeated checks of a prepared document. Peak RSS includes process startup and preparation. Repeated checks exclude preparation unless `--prepare-each` is supplied. These are fresh-process and prepared-document measurements, not OS cold-cache claims. Expected violations and declared cutoffs are validated outcomes; an unexpected verdict or graph count fails the driver.

The native RSS integration test requires the operating system's `/usr/bin/time`. Run it with `cargo test -p model-workbench-lab --test cli run_keeps_a_fresh_child_and_prepared_measurement_separate -- --ignored --exact` on a profiling host.

The lock registry includes scopes 2, 4, 6 and 8 in explicit relational and guarded-update forms. Complete graph counts are checked against closed-form counts. The package registry includes labeled and representative structural enumeration at three and four atoms. `startup-dags` enumerates all 543 graphs; `startup-live` first generates and pins a nonempty graph. Every receipt records the exact model source digest and options. Fencing safe/broken policies and quorum disjointness, robust design, and full design enumeration are registered too. `--execution auto|enumerate` selects optimized or baseline execution independently of structural generation.

## CPU samples

```sh
mise run profile:cpu lock6-relational --duration 30
# Same-user macOS fallback when Instruments cannot start; no security-setting changes:
mise run profile:cpu lock6-relational --cpu-backend sample --duration 30
mise run profile:analyze target/profile/cpu/CAPTURE
```

macOS defaults to the **CPU Profiler** template. Its `cpu-profile` XML weights are cycles, not elapsed time. The export is also directly readable by Perfetto. Captures retain raw `.trace`, exact copied binary/dSYM, UUID and content hashes, exported stacks, flamegraph, and self-weighted hotspot summary. Analysis rejects changed binaries or symbols. The Instruments address resolver and hotspot reducer are reused from constraint-solver with their MPL-2.0 notices.

A real local Time Profiler attempt launched and completed the target but timed out saving its recording; the retained trace failed export with `Document Missing Template Error`. The same frozen binary completed recording using CPU Profiler. Available templates can be inspected with `xcrun xctrace list templates`, and `--cpu-template` selects one explicitly. Preflight records Xcode and developer authorization state; disabled developer authorization alone does not establish the cause of a failed recording. Target exit status is retained independently from profiler failure. These tasks do not change security settings.

The `sample` recording duration accepts 1–295 seconds, leaving a five-second workload buffer within the native 300-second limit. CPU Profiler recordings accept 1–300 seconds.

The explicit `sample` backend launches the real workload and samples its live PID with `/usr/bin/sample`. Its parser conserves inclusive tree counts while attributing only residual self weights, and validates the sampled image UUID. These weights are **periodic thread-stack observations**, not CPU nanoseconds or uninstrumented elapsed time. The raw call graph remains available for inspection. A failed Instruments capture is retained separately rather than overwritten by a fallback.

Linux uses per-thread, user-space `perf` sampling with frame pointers at 99 Hz.
The default event is `cpu-clock:u`. Select `task-clock:u` for task clock periods
or `cycles:u` for hardware cycle weights.

```sh
mise run profile:cpu lock6-relational --duration 10 --perf-event cycles:u
```

The capture records the selected event and the profiler and workload statuses.
Folded stacks and flamegraphs report sample counts. The analysis records the
raw sample count and sum of event periods separately under `perf_periods`.
Its unit identifies clock event periods or hardware cycles. Kernel or
permission failures retain partial evidence.

On x86-64 Linux, use the in-process gperftools backend when kernel perf
events are unavailable. Supply the absolute path to a trusted
`libprofiler.so` from the distribution package or its private extraction,
plus GNU `readelf` and `addr2line` on `PATH`. Choose a library path without
spaces or colons because the dynamic loader treats those as separators.

```sh
mise run profile:cpu lock6-relational --duration 5 --cpu-backend gperftools \
  --gperftools-lib /usr/lib/x86_64-linux-gnu/libprofiler.so.0
```

With a previously built profiling binary, use the same driver directly:

```sh
uv run --locked python scripts/profile_capture.py cpu lock6-relational \
  --binary /path/to/model-workbench-lab --duration 5 --cpu-backend gperftools \
  --gperftools-lib /usr/lib/x86_64-linux-gnu/libprofiler.so.0
```

The backend requests a 100 Hz process CPU timer and records the observed
period from the raw profile. Flamegraph weights count timer observations.
The same profiled process supplies the workload receipt and capture status.
Analysis holds the frozen ELF and capture hashes, resolves executable frames
from the recorded process mappings, and marks frames in other objects as
external. Child captures are separate artifacts. Restarting analysis from the
retained directory uses the recorded mapping path even if the directory moved.
See the [profiler runtime options](https://gperftools.github.io/gperftools/cpuprofile.html).

## Heap and RSS

```sh
mise run profile:mem lock6-relational
# On a qualified Linux machine only:
mise run profile:jemalloc lock6-relational
```

DHAT reports allocation traffic and peak live heap. Linux jemalloc snapshots report estimated sampled live bytes, with allocation stacks at bounded phase checkpoints; they cannot measure transient allocations freed between snapshots. Process peak RSS includes more than the Rust heap. Keep these measurements separate.

Allocator features are native-only and mutually exclusive. Ordinary release timing builds use the system allocator and no phase observer. Instrumented builds aggregate nested inclusive/exclusive phase durations; no event vector grows with explored edges. Jemalloc dumps at most one checkpoint per phase, plus prepared/completed checkpoints, and disables automatic high-water dumping.

## Evidence identity

New binaries embed a build-time digest of product source, manifests, lockfile, grammar and model files, plus revision, compiler, target, feature and flag identities. Capture-time tree identity is recorded separately, so a copied binary is never mislabeled as built from later edits. If its original source directory is absent, `identity` still returns embedded build metadata; capture-time tree, revision, and tool probes become null.

It never substitutes the current working directory as a different source tree. Private `.codex` configuration and generated outputs are excluded. For a disposable source export without Git metadata, set `WORKBENCH_SOURCE_REVISION` to the full frozen revision hash when building; otherwise the embedded revision is explicitly `unavailable-source-export`. Frozen legacy baselines can explicitly use `--identity-from` only when the prior manifest's binary hash matches exactly.

Capture manifests preserve raw files, individual artifact hashes, workload and profiler terminal status, allocator settings, phase aggregation, and completeness. A missing profiler, attribution, phase receipt or terminal status fails capture. Normal tasks inherit the configured compiler cache; they do not clear Kache or other wrappers.

Focused evidence/parser contracts run with `mise run check-python-runtime`; Rust workload/RSS controls run with `cargo test -p model-workbench-lab`. Actual CPU/heap captures are separate runtime evidence, not implied by these tests.

## Role enrollment workloads

The `roles-` workloads vary admitted settings, joinable roles, and shortest
failure length independently. The sparse fact admits four settings.
Removing it admits 1,024 settings without adding actions. Adding four
joinable roles changes the reachable graphs. The dense admission-only
comparison can project the unread flag set and check four representatives
of the 1,024 settings. The fixed early and late failure scenarios share
one source and have shortest witnesses of two and seven actions.

The dedicated Forgejo validation ref runs
`scripts/forgejo/measure-role-enrollment.py` with three release binaries.
Its uninstrumented arm keeps full-process wall time, CPU and process RSS
separate from prepared-document check time. A Linux lab sample reads its
own RSS high-water mark at the end of the workload. The phase arm uses
exclusive generation time to keep nested initialization and behavioral
execution out of the admission timer.

Phase and allocation captures include
preparation and any required pin setup, and witness runs include replay.
The DHAT arm retains raw allocations and summarizes allocation counts and
peak live bytes separately from timing.

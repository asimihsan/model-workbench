# Migrate scripts to versioned check reports

Run `model-workbench --version` to see the package version and compiled
source revision. It uses the same identity as check reports. A build
without an embedded revision prints `unknown`, while JSON uses `null`.

Use this guide to read solver selection and checked evidence in a script
that already consumes `model-workbench check --json`.

(check-a-subset-of-declared-queries)=
## Check a subset of declared queries

With `--all`, repeat `--scenario` or `--property` to filter the batch.
A row must match one value from each dimension you supply. Workbench
runs the matching declarations in source order.

For the commands below, [use the CLI from your checkout](getting-started.md#session-cli).

```sh
model-workbench check design.model --all --scenario Safe --scenario Risky \
  --property NoLoss --property EventuallyDelivered --json
```

Filtered JSON uses `model-workbench/check-selection/v1`. Its
`request.selection` contains the filters, the ordered declarations
and the number of requested combinations the model did not declare.
`totals.queries` counts selected rows. Text output reports both
inventory sizes and gives examples of missing combinations.
A filter that matches no selected declaration is an input error.

Use text or unpinned `--json` for filters. The pinned `--json-v1` and
`--json-v2` batch formats remain available for whole-model checks.
When comparing a subset with a full batch, `compare-runs` reports
omitted rows as unchecked on the filtered side.

Rust producers set `BatchRequest::selection` to `None` for full
batches. `Envelope::decode` accepts both full and filtered reports.
Consumers that require the complete declared inventory can require
`BatchSchema::CheckAllV2`.

## Keep the current report during migration

Use `--solver exhaustive --json-v1` to pin the legacy exhaustive
format. It uses `model-workbench/check/v1` for a single check
and `model-workbench/check-all/v1` for a batch. An explicit owned check
with `--solver owned --json-v1` has its own legacy
`model-workbench/owned-structural-check/v1` format, with an `outcome`
field instead of `result.verdict`.

For check commands, `--json` requests the latest report schema,
currently v2. Use `--json-v2` to pin v2 and `--json-v1` to pin the legacy
format. Native declared checks and batches use automatic selection by
default in text and v2. The legacy v1 format uses exhaustive checking
unless you explicitly request its owned report. An explicitly owned
batch requires a v2 report.

| Option | Supported output |
| --- | --- |
| Single exhaustive check with diagram export, `--progress` or `--ad-hoc` | Text or `--json-v1` |
| Single check that reuses a declaration or synthesizes one | `--declared-or-ad-hoc --json` |
| Batch with `--verdict-words` | Text |
| Single auto check with `--proof-out` | Text or v2, with proof checking within `--work-limit` |
| Single owned check with `--proof-out` and v2 output | Proof checking within `--work-limit` |
| Legacy single owned check with `--proof-out` | Text or `--json-v1`, with optional `--proof-work-limit` |

## Read a report from Rust

The protocol crate reads a complete v2 report and checks that the request
and results agree. Generate a report for the guarded rack failover policy,
then read it from an example that depends only on the protocol crate.
Build the native CLI before running these commands.

```sh
cargo build --locked --release -p model-workbench-cli
"${CARGO_TARGET_DIR:-target}/release/model-workbench" check examples/rack-failover/rack_failover.model \
  --scenario guarded --property Available --json-v2 > report.json
cargo run -p model-workbench-protocol --example read_check_report -- single report.json
```

The reader prints `guarded / Available: Holds`. Pass `batch` for a file
created with `check --all --json-v2`. The reader prints each result or
diagnostic and then the number of completed checks. A pinned check adds
`[pinned configuration]` to its result. The reader exits successfully
when the report decodes, including when the report records a violation
or an unresolved `Cutoff`.

## Generate the field reference

Use the source revision of the CLI your script calls. From the repository
root, generate the single-check and batch schemas with their field
reference into a new directory.

```sh
mise run schemas:reference -- target/check-schema-reference
```

Each Markdown table identifies the fields and their requiredness within
the declaring object or union branch. Use the corresponding JSON Schema
to validate a report, including conditional fields. Read the evidence
fields to decide whether a check completed or reached a resource limit.

## Try v2 with the same algorithm

From the repository root, build the [native CLI](getting-started.md).
Run one model check in both report versions.

```sh
cli="${CARGO_TARGET_DIR:-target}/release/model-workbench"
model=examples/fair-lock/fair_lock.model
reader=examples/structural-proof/read_check.py
evidence=$(mktemp -d)
"$cli" check "$model" --scenario Strong --property NoStarvation \
  --solver exhaustive --json-v1 > "$evidence/v1.json"
"$cli" check "$model" --scenario Strong --property NoStarvation \
  --solver exhaustive --json-v2 > "$evidence/v2.json"
python3 "$reader" "$evidence/v1.json"
python3 "$reader" "$evidence/v2.json"
"$cli" compare-runs "$evidence/v1.json" "$evidence/v2.json"
```

Both summaries report the same verdict and work. The comparison can
report changed options because v1 omits the requested solver, while v2
records the explicit choice.

The reader accepts
the two ordinary single-check schemas. It reports whether it understood
the output, so keep the Workbench command's exit status when deciding
whether a check passed. A declared expected violation can pass. The
summary labels `coverage_scope` as `scenario` or `pinned_configuration`
so a scripted review can tell which configurations the verdict covers.

| Field | Legacy exhaustive | Version 2 |
| --- | --- | --- |
| Schema | `model-workbench/check/v1` | `model-workbench/check/v2` |
| Error | Top-level `diagnostic` | `status: "error"` with `diagnostic` |
| Verdict | `result.verdict`, such as `instance-found` | `result.verdict`, such as `instance_found`, under `status: "checked"` |
| Selected engine | Exhaustive by choice of legacy format | `result.solver.selected` |
| Exhaustive statistics | `result.stats` | `result.evidence.stats` when evidence kind is `exhaustive` |
| Work limit | `request.options.work_limit` | `request.work_limit` |

Check the schema identifier before reading fields. Reject unknown
schema versions, statuses and verdicts in automated decisions. Counts and
work units use decimal strings, including values beyond the range JavaScript
numbers can represent exactly. A missing statistic is unavailable. A
reported `"0"` is a measured zero.

## Read an automatically selected result

```sh
model=examples/structural-proof/publishing.model
"$cli" check "$model" --scenario S --property Valid \
  --json > "$evidence/auto.json"
python3 "$reader" "$evidence/auto.json"
```

For supported large structural queries, auto can choose the owned solver.
Read `result.solver.reason` to see the planning decision. You can use
`--solver owned --json-v2` to require the owned solver in a build that
includes it. If you need the previous enumeration order, request
`--solver exhaustive`. It also preserves the previous exhaustive witness
order and graph statistics. A SAT-backed check can return a different
valid configuration. The two algorithms charge work differently, so
compare completion and measured resource use at a stated limit.

The text options for diagram export, progress, ad hoc checks,
`--quality` and `--verdict-words` retain exhaustive checking when no solver
is specified. Checking a pinned configuration uses the typed evaluator.

When the evidence kind is `structural_sat`, read `result.evidence.basis`
and the phase usage in `result.evidence.work`. A typed target witness was
evaluated against the source model. A checked target contradiction
supports absence of a violation or match, with admissibility evidence as
required by the check. A checked facts contradiction establishes that the
facts admit no configuration. It produces `no_admissible_configuration`.
A cutoff or unsupported result leaves the question unresolved.

An exhaustive v1 check with no admissible configuration returns a
`no_instance` diagnostic. In v2, read the checked
`no_admissible_configuration` verdict with evidence kind
`exhaustive_no_instance` and no statistics. The CLI returns exit
status 2 in both cases.

Add `--trace PATH` to a single check using `--json` or `--json-v2`.
The `trace` receipt records `saved` with the trace SHA-256, `unavailable`
when the check produced no replayable trace, or `failed` with a diagnostic.
A write failure preserves the check verdict in JSON and returns exit
status 2. The output file uses the existing format accepted by `replay`.

Add `--instance-out PATH` to a single v2 check to save its typed
configuration. The `configuration` receipt uses the same publication
statuses. For a checked absence, the saved configuration can demonstrate
that the facts admit a configuration. The contradiction proof establishes
absence separately. Pass `--instance PATH` to check that configuration
against a declared query. The v2 request records the decoded
configuration under `request.pinned.instance`. A pinned check uses the
typed evaluator and makes a claim about that configuration alone.
It does not judge the scenario's overall expectation. Pinned checks
cannot use `--solver owned` or `--proof-out`.

In the publishing example, the owned solver proves that publishing
requires staging. To save its checked target contradiction, add
`--proof-out PATH` to the single check. Inspect the separate proof
publication status before depending on that file. Use
[structural evidence](structural-evidence.md) to check a saved proof.

## Read batches and compare results

For batch results, replace `--scenario` and `--property` with `--all`
and select `--json-v2`. Save proofs through individual checks. The batch
returns `model-workbench/check-all/v2`. Walk the
`rows` array in source order. Read each row's `status` and its `result`
or `diagnostic`, as in a single report. The work limit applies per query,
and each row can select its own engine. Examine each row's evidence and
use `totals` for the batch summary.

Pass `--trace-dir DIRECTORY` with `check --all --json` or
`--json-v2` to save replay files. The request records `save_traces`
and each row reports its `trace` status. See the
[batch trace filename](report-formats.md#batch-trace-filenames).
Rerunning a batch replaces an
existing trace for the same query. A file write failure leaves the
associated check result in the report and returns exit status 2.
An unavailable output directory produces a setup diagnostic before
any checks run.


Different solvers can find different valid witnesses. Compare verdicts
and verify each witness against the original model. Compare performance
using elapsed time and resource limits for each algorithm. The number of
exhaustive work units and the number of SAT work units measure different
operations. In v2, the verified SAT budget records a work-accounting
version and separates target, facts, typed verification, and proof
verification.

Generate machine-readable Draft 2020-12 schemas with
`mise run schemas:generate -- OUTPUT.json check-v2` or the
`check-all-v2` selector.


## Migrate a verified Rust caller

`check_with_verified_solver` and `check_with_retained_proof` use automatic
selection if their requested solver is `None`. Pass
`Some(SolverMode::Exhaustive)` to keep the previous enumeration or obtain
its statistics. `check_with_solver` still uses exhaustive checking when
its mode is omitted. A pinned check continues to evaluate the supplied
configuration directly.

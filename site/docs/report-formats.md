# Machine-readable report formats

Read the top-level `schema` field before interpreting a CLI report. Pin
the check format with `--json-v1` or `--json-v2` when a program needs a
specific representation. Bare `check --json` selects the latest format.
Other commands use their own version rules.

## Check reports

The following schema names all start with `model-workbench/`.

| Command | Schema suffix | Main fields |
| --- | --- | --- |
| `check --json-v1` | `check/v1` | `result.verdict`, `diagnostic` and separate artifact publication |
| `check --all --json-v1` | `check-all/v1` | Per-query `rows`, request options and `totals` |
| `check --solver owned --json-v1` | `owned-structural-check/v1` | Top-level `outcome`, solver work and optional proof publication |
| `check --json-v2` | `check/v2` | `status`, `result.verdict`, selected solver and engine-specific `evidence` |
| `check --all --json-v2` | `check-all/v2` | Per-query `rows` carrying a v2 result or diagnostic, and batch `totals` |

Ordinary v1 spells arrangement outcomes `instance-found` and
`instance-not-found`. V2 and the legacy owned report use underscores.
Every batch row has its own work allowance. The batch can fail before
it discovers the query inventory.

A check's verdict and its exit code answer different questions. A
violation can satisfy an explicit `expect violation` and exit 0. A
publication error can exit 2 after a checker already produced a result.
A cutoff leaves the property unresolved even if the output contains
states, transitions or partial evidence.

With `--trace PATH`, a single v2 check includes a `trace` receipt with the publication status and,
when saved, the SHA-256 of the replay file. With `--instance-out PATH`,
read the `configuration` receipt for the saved instance file. With
`--instance PATH`, read `request.pinned.instance` for the supplied
configuration. If it could not be decoded, this field is null.

(batch-trace-filenames)=

A v2 batch with `--trace-dir DIRECTORY` includes a `trace` receipt on
each query row. The report keeps write failures separate from the check
verdicts and counts. The usual filename is
`SCENARIO-PROPERTY.trace.json`. If that filename exceeds 255 bytes,
Workbench uses `batch.DIGEST.trace.json`, where `DIGEST` is the SHA-256
of the usual filename encoded as UTF-8. The trace itself retains the
full scenario and property names.

Forgejo retains the Draft 2020-12 check schemas, field reference, and
sample CLI reports in the `check-report-contracts` artifact. Use its
`build-identity.txt` and `SHA256SUMS` to match the files to the tested
revision. To regenerate the material locally, run
`mise run check:examples -- NEW_DIRECTORY`. The same artifact includes
the recording and quality schemas. The repository's `schemas/` directory
contains the single and batch check baselines. Compare a saved schema
with a fresh export using `mise run schemas:check -- SCHEMA.json FORMAT`.

Rust applications can decode complete v2 reports with
`model_workbench_protocol::check::v2::Report::decode` for a single check
or `model_workbench_protocol::check::v2::Envelope::decode` for a batch.
The readers check the reported request, results, evidence receipts, and
batch totals. Use `CheckResultV2::decode` when you have only a result
object. The protocol crate also provides `BatchWriter` to write a
header, then each row, then the totals. It sends rows directly to the
output writer as they arrive. Use Workbench to verify the model evidence.

[Check migration and exit details](check-report-migration.md).

## Schema direction and evidence checks

Run `mise run contracts:list` to see the direction of each protocol export.
The single and batch v2 schemas describe serialized reports. For a saved
file, use a reader for that version and check its exact source, request,
and artifacts before using the evidence.

| Constraint | Where to check it |
| --- | --- |
| Fields, union tags and required nullable values | The schema for that report version |
| Decimal work counts and bounded page limits | The shared scalar in the schema and protocol reader |
| A saved trace receipt requires witness evidence | The schema's conditional rules and the typed reader |
| A row matches its request, or totals match the actual rows | The typed reader |
| A witness executes against the original model, or a proof establishes a contradiction | Workbench's replay or proof checker |

When changing an exported format, compare it with the release that
produced the files your integration reads. A newly required input can
reject a formerly accepted document. A newly emitted tag can break a
reader that handles every tag in the previous output. Use the historical
files and readers to check the affected direction and record the version
decision with the release.

## Investigation reports

| Command | Schema suffix | Where to read the result |
| --- | --- | --- |
| `contrast --json`, one alternative | `contrast/v1` | Baseline replay, its assessment under the alternative and the independent alternative check |
| `contrast --mode behavior --json`, repeated alternatives | `contrast-batch/v1` | Per-alternative rows, status and publication errors |
| `fairness --scenario … --json` or `--setting … --json` | `fairness/v1` | Ordered rows, comparison status and replay evidence status |
| `quality` | `quality/v1`, `quality/v2` or `quality/v3` | Per-probe evidence and any declared expectation judgment |
| `enumerate` | `enumeration/v1` | `status` and ordered `configurations` |
| `enumerate --solver owned` | `owned-enumeration/v1` | `completion.status`, ordered `configurations`, `work`, and `next_cursor` |
| `refine --json` | `refinement/v1` | Initial-state, named-transition and safety transfer failures with concrete prefixes |
| `review inventory` | `review-inventory/v1` | Source-ordered declared checks, verified traces and scoped fairness evidence. Rust consumers can call `review::Inventory::decode`. |
| `review inventory` with a recording attachment | `review-inventory/v2` | Declared checks and conformance receipts in citation order. Rust consumers can call `review::conformance::ConformanceInventory::decode`. |
| `review inventory --temporal-comparison …` | `review-inventory/v3` | Declared checks, optional recordings and bounded temporal comparison receipts. Rust consumers can call `review::comparison::ComparisonInventory::decode`. |
| `review inventory` with scenario or property filters | `review-inventory/v4` | Explicit selection from the source-ordered declarations, selected check results and optional attachments. Rust consumers can call `review::scoped::ScopedInventory::decode`. |
| `review verify --json` | `review-verification/v1` | Completion status, file digests and item dispositions. Rust consumers can call `review::verification::Verification::decode`. |
| `check-recording --json` | `recording-check/v1` | `result.status` and its matching path, mismatch or unresolved step |
| `check-recording --operation-mapping … --json` | `operation-recording-check/v1` | Matching model path with external command boundaries, mismatch or unresolved step |
| `replay-proof --json` | `structural-proof-replay/v1` | `status`, checked phase, work and any diagnostic |

Download the Draft 2020-12 schemas for
{download}`review inventory v1 <review-inventory-v1.json>`,
{download}`review inventory v2 <review-inventory-v2.json>`,
{download}`review inventory v3 <review-inventory-v3.json>`,
{download}`review inventory v4 <review-inventory-v4.json>`,
{download}`review verification v1 <review-verification-v1.json>`,
{download}`operation mapping v1 <operation-mapping-v1.json>`, and
{download}`operation recording check v1 <operation-recording-check-v1.json>`.
Review inventories carry the version at `header.schema`. The native
review command reproduces the checks and attachments after validating
the saved format. A temporal attachment binds the original report's
bytes and reruns its model evidence. It leaves saved trace files alone.
The `check-report-contracts` artifact includes field references and the
native SQLite and service-desk review examples. To generate the review
and operation-mapping reference locally, run
`mise run schemas:reference -- NEW_DIRECTORY review`.

Use `review verify --json` for an automation receipt after reproducing
the inventory and checking every citation. The receipt carries SHA-256
digests of the source, inventory, and Markdown. It lists every
inventory-local ID in order with its kind and `cited` or `omitted`
disposition. The reason for an omission stays in the Markdown.

A bounded temporal comparison can finish while alternative loops remain
open. The review remains unresolved in that case. Find the count in
`progress.open_alternatives` in the attached report or use the text
output from `review draft` or `review verify`.

A `complete` receipt covers the selected evidence, including
reproduced violations and explained omissions. Read the associated
inventory for missing requested combinations. An `unresolved` receipt
returns exit 3. Some diagnostics also return exit 3 without a receipt.
Check the exit status and decode stdout before using the receipt. A
human reviewer still evaluates the prose.

The Python example reads a receipt produced by a trusted Workbench
run. It checks the three file digests and the ordered inventory items.
It reports omitted items and, for scoped inventories, missing requested
combinations. Run it from the repository root with the four saved files.

```sh
python3 -B examples/design-review/read_verification.py \
  desk.model inventory.json review.md verification.json
```

The reader exits 0 for a consistent complete receipt, 3 for a
consistent unresolved receipt, or 2 for invalid input. Matching digests
establish that the receipt refers to these files. To reproduce the
findings and check the actual citations, rerun `review verify`.

Use `model_workbench_protocol::proof_replay::Report::decode` to read a
proof replay receipt and check that its fields agree. A verified
receipt includes the model and proof digests and work within the
requested allowance. An unverified receipt includes a diagnostic.
To verify the reported contradiction, run `replay-proof` with the
original model, proof, query and phase. Export the receipt schema
with `mise run schemas:generate -- proof-replay.json proof-replay-v1`.

The quality manifest selects its report version. Read both the report
status and each probe's judgment before treating a quality run as a
pass. Enumeration can return configurations with status `more` or
`cutoff`. A page of configurations alone does not establish exhaustion.
Rust consumers of exhaustive enumeration can use
`model_workbench_protocol::enumeration::Report::decode` to check the page's
counts and common provenance. The owned reader checks for duplicate
assignments, inconsistent publication filenames, and invalid cursor
metadata. Use the original model to check a saved configuration or
resume the search.

The owned enumeration v1 schema expresses the integer page limit of 1
through 128 already enforced by the v1 reader. The nested work allowance
uses a decimal string.

For a saved configuration, use
`model_workbench_protocol::configuration::ConfigurationArtifact::read`.
It accepts whitespace and object field reordering. Use `read_canonical`
when you need the exact compact encoding produced by Workbench. Both
readers check collection order and value limits. Verify the source and
payload digests separately, then check the configuration against the
target scenario before relying on it.

For comparison reports, pass the saved JSON bytes to the corresponding
reader in `model_workbench_protocol`. Export the schema for other languages
with `mise run schemas:generate -- OUTPUT.json FORMAT`.

| Report | Rust reader | Schema format |
| --- | --- | --- |
| Fairness | `fairness::v1::Report::decode` | `fairness-v1` |
| Selected replay pair | `fairness::relaxation::SelectedEvidence::decode` | `fairness-evidence-v1` |
| Single fairness changes | `fairness::relaxation::Report::decode` | `fairness-relaxation-v1` |
| Distinguishing schedule | `contrast::distinguish::Report::decode` | `distinguishing-schedule-v1` |
| Distinguishing lasso | `contrast::distinguish_temporal::Report::decode` | `distinguishing-lasso-v1` |
| Single contrast | `contrast::v1::Report::decode` | `contrast-v1` |
| Batch contrast | `contrast::v1::BatchReport::decode` | `contrast-batch-v1` |
| Exhaustive enumeration | `enumeration::Report::decode` | `enumeration-v1` |
| SAT-order enumeration | `owned_enumeration::Report::decode` | `owned-enumeration-v1` |
| Refinement report | `refinement::Report::decode` | `refinement-v1` |
| Refinement mapping | `refinement::MappingDocument::decode` | `refinement-mapping-v1` |

For the browser and WebMCP, select the field before validating it.
Use `fairness-assumptions-v1` for the inspection's `report`.
After replay with `explain_fairness`, use `replay-fairness-v1` for
`report.fairness` and `replay-disabling-v1` for `report.disabling_edges`
on a repeating execution. A finite replay returns null fairness and omits
the transitions. Schema validation checks the shape of these fields.
Replay the trace against the model to establish which actions were enabled.

### Check one scheduling assumption at a time

Pass the [Print Shop model](models/print-shop.md) as `source` to the
native or WebAssembly JSON gateway. Set `operation` to `relax_fairness`,
`scenario` to `RoutineInspection`, `property` to `AllOrdersPrinted` and
`work_limit` to the string `"5000000"`. To pin a configuration, pass the
saved instance as a string in `instance`. Otherwise omit that field.

Validate `report.relaxation` with `fairness-relaxation-v1`. Inspection
has its own allowance of 5,000,000 work units. The checker uses the
same configuration for the baseline and every edit. It weakens each
labeled strong rule and drops each labeled rule, always starting from
the original source. The limit of 64 rows includes the baseline.

In Print Shop, dropping `BellHandling` preserves progress. Dropping
`Warmup` or `LedgerInspection` gives a violation. The report says
nothing about removing two rules together.

Read `comparison` and `evidence` separately. The last check can finish
just as the shared allowance runs out, leaving a violation with no
verified replay. A verified row identifies the exact edited source and
trace by their SHA-256 digests.

To get one pair from the gateway, add `"evidence_row": 3` to the Print
Shop request. The integer ranges from 0 (baseline) to 63. Use the row
ordinal from the report. Each request runs the full comparison. Selecting
a row changes neither the comparison nor its work charges.

Validate `report.selected_evidence` with `fairness-evidence-v1`. When
`artifact.status` is `pair`, save `artifact.source` and `artifact.trace`
exactly as UTF-8 without adding a newline. Match both digests against
row 3 and replay the trace against the edited model. The original pin
belongs to the original model. Decoding alone cannot verify a failure.

A missing row, unresolved check, holding guarantee or incomplete replay
returns `missing_row`, `unresolved`, `no_violation` or `replay_unavailable`,
respectively. A later cutoff leaves earlier verified pairs available.
The gateway returns `size_limit` if the pair exceeds 2 MiB before JSON
escaping. To save every pair locally, use the Print Shop command with
`--trace-dir`.

### Inspect the guards on a repeating trace

For a repeating trace, the engine accepts an optional decimal string
`guard_work_limit` alongside `explain_fairness: true`. Validate
`report.guards` with `replay-guards-v1`. The diagnostic visits retained
disabling steps in rule order. A false guard can identify a half-open
UTF-8 byte range in the source. An unchanged update or a relation with
no changing successor can also disable an action. A cutoff leaves the
replay intact. Check `exhausted` and `unstarted` before interpreting
missing details. Finite traces omit this report.

The native and WASM JSON gateway accepts `compare_fairness` with
`source`, a temporal `property`, an ordered array of 1 to 64 `scenarios`
and a decimal string `work_limit`. Optionally supply an `instance`
artifact string. Every scenario must have the same scope and configuration.
Set `reuse_graph` to false to rebuild each graph. Reuse preserves the
logical work charge.

Validate `report.comparison` with `fairness-v1`. The outer `pin_sha256`
identifies the exact artifact bytes or is null for an unpinned request.
Use row ordinals because names can repeat. For example, compare
`EventuallyFulfilled` in the Transactional Outbox scenarios `WeakRelay`,
`UnscheduledConsumer` and `ScheduledRelay`. The first two violate the
property. The last holds. The first listed hold need not use the weakest
assumptions. Check trigger coverage to see whether a response was owed.

To compare settings, add `coordinates` in the same order as `scenarios`.
Supply one distinct vector per distinct scenario. Each vector has the
same length, up to 64 integers from 0 to 255. Only a singleton can use
an empty vector. For example, `[[0,1],[1,0],[1,1]]` places both first
settings below the third. Neither of the first two is below the other.

Read `rows[i].setting.minimality` and `predecessor`. A lower setting that
holds establishes dominance. If no lower setting holds but a lower check
remains unresolved, minimality is unresolved too. The order comes from
the caller and applies only to the listed settings. Omit `coordinates`
for an ordered comparison that permits repeated scenario names.

Read `summary.comparison` and `summary.evidence` separately. Searches run
first. Strict replay shares the remaining allowance across violations.
A search can finish with too little work left to replay its witness.
The gateway reports replay status without writing trace files.

The `shorten_loop` operation takes `source`, the original `trace` string
and a decimal `work_limit`. Validate the report with `loop-shortening-v1`.
Its two digests identify the input bytes. Only `shortened` carries a new
trace. `unchanged` means the replayed loop has no exact repetition.
A `cutoff` names the interrupted phase and gives no replacement.
The work limit covers both strict replays and the scan for repetition.
The result makes no claim about shorter paths elsewhere in the model.

The refinement reader checks counts, source digest formats, and
failure prefix shapes. Replay against the original two models
with `replay-refinement` to verify the claimed failure.

The Rust engine's `RefinementReport` still exposes the report fields,
`rejects`, and `evidence`. Use `into_protocol()` before moving fields
or destructuring the portable report. Read a mapping with
`report.mapping.as_ref()` and match `refinement::Schema::V1` for
the version. The v1 JSON fields and command exits are unchanged.

The repository keeps the fairness, single contrast, batch contrast,
and exhaustive enumeration schemas in `schemas/`. CI compares each
with a fresh export. Generate the refinement report and mapping
schemas using the formats in the table.

The contrast reader checks that the assessment agrees with the reported
replay and stage status. For batch contrast it also checks the shared
budget and baseline trace digests across alternatives. Use Workbench with the
original model and trace to verify an execution.

For Rust code that indexed the contrast payload through `serde_json::Value`,
use the typed `input_changes`, `assessment`, and `Side::assumptions` fields.
Match `Assessment::Detailed` for path evidence. `Assessment::Summary`
covers reports without path evidence, including cutoffs and errors.

Rust readers can use `model_workbench_protocol::quality::v3::QualityReport::decode`
for all three quality report versions. The reader checks consistency between
the verdict, probe status, and evidence. A completed action scan requires
exhaustive evidence. A completed probe requires an exact work charge.
A definitive fault or witness finding requires a completed probe.
An incomplete probe can still record positive observations, such as
calls observed before a witness scan reached its limit.

To verify the underlying result, run the corresponding check in
Workbench with the original model. Run
`mise run schemas:generate -- quality.json quality-report` to export the
Draft 2020-12 schema for independent validation. The repository's
`schemas/` directory contains the quality report, manifest, and action
activity schemas, along with the recording, observation mapping, and
recording report schemas. CI compares them with fresh exports.

Rust producers can use `model_workbench_protocol::quality::v3::QualityWriter`
to write each probe as it completes. Supply the selected report version,
engine identity, and source digest to `begin`, call `write_probe` for each
row, then pass the completion status and totals to `finish`. A write
failure leaves an incomplete report.

[Contrast details](reference.md#fairness-contrast-json) ·
[Quality report details](reference.md#model-quality-reports) ·
[Recording report details](reference.md#recording-checks).

## Evidence and readers

Stored traces, configurations and contradiction proofs carry their own
version and identity. Use `replay` to validate a trace, `--instance` to
check a stored configuration and `replay-proof` to verify a proof.
Report comparison describes recorded outcomes and selections across
runs. It does not replay traces or verify proofs.

The browser engine returns JSON with an `ok` flag and a report `kind`
on success. The worker posts that JSON as the `response` string in a
message with a request `id` and `revision`. Check outcomes use snake
case.

Use the CLI's versioned schema for files consumed by automation.
Decode decimal-string work limits and counters without rounding them
through a JavaScript `Number`.

[Compare saved check results](how-to.md#compare-two-saved-check-results) ·
[Structural proof checks](structural-evidence.md).

### Verified checks through the worker interface

The `check_verified` worker operation takes `source`, `scenario`,
`property`, and an explicit `solver` choice of `auto`, `exhaustive`, or
`owned`. It accepts the same `options` as `check` and an optional
`instance` artifact. Its `report.result` uses the same v2 payload as
the native CLI. Read `result.solver.selected` and `result.evidence` to
see what the checker established. The response includes saved
configuration and replay artifacts when the check produces them.

For a pinned check, compare `report.pin_sha256` with the lowercase
SHA-256 digest of the exact UTF-8 `instance` string you sent, including
whitespace. A passing invariant can return no assignment. The digest
still distinguishes two configurations of the same scenario. Unpinned
responses omit this field. Older pinned responses lack this check.
Rerun them before relying on the configuration identity.

The browser starts with **Automatic selection**. To choose a solver,
open **Advanced search options** and change **Verification engine**.
**Require exhaustive** keeps the verified report. **Legacy exhaustive
report** uses the older reporting path. Try the [publishing permissions model](structural-evidence.md).
A supported large structural check can use the owned solver. Small
search spaces, behavioral checks and temporal checks still use exhaustive
checking. Read the selected engine and reason alongside the verdict.

The standalone WASM crate keeps the solver behind its
`owned-structural-solver` feature. Run
`mise run check:wasm -- --owned-solver` to check native parity.
`mise run web:build` enables the feature in `target/web`.
For the solver-disabled control, run
`mise run web:build -- --without-owned-solver`. An unpinned `auto`
request in this build tries exhaustive checking. Completed reports record
`solver_unavailable`. Publishing can exceed the enumerator's domain limit
and return a diagnostic instead. `mise run web:solver-test` tests that fallback in Chromium
and WebKit. The previous explicit `--owned-solver` build flag still
writes the enabled bundle to `target/web-owned-solver`.

The exported modeling skill includes a `model-workbench/skill/v1`
manifest with the build identity and digests for the packaged files.
Use `model_workbench_protocol::skill::Manifest` to read the typed
inventory and `model-workbench skill write DIR --check` to compare
it against the embedded skill. Generate its schema using
`mise run schemas:generate -- skill-manifest.json skill-manifest-v1`.

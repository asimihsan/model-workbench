# Contributing

Use the pinned Mise and Rust toolchains. Record the source revision and tool versions with performance profiles.

Run the Mise task named in the failing Forgejo step from the checkout.
Install pinned tools explicitly. After installing the locked Rust toolchain,
`mise run setup:browser` prepares the browser tools and test runtimes.

Run focused tests first, then the applicable repository gates:

```sh
mise run check-rust
mise run check-python
mise run check-python-runtime
mise run check-package-search
mise run proof:verify
mise run proof:mutations
mise run check-wasm
mise run site:lint
mise run site:preflight
mise run site:check
mise run site:build
mise run web:test
```

`mise run site:preflight` checks Sphinx anchors and references without building the native or WASM engine.
Use `mise run ci:artifact-budget -- refs/heads/main` to check the public CI evidence limit.
Pass the exact Forgejo validation ref to check a specialized release.

Run `mise run ci:checks` from a clean checkout with locked dependencies
and pinned oracle tools. It installs the pinned browser tools and
runs the ordinary Forgejo checks in workflow order. It saves report,
conformance, oracle, and proof evidence under `target/ci-checks.*` and
packages the tested site in `target/site-artifact.tar.gz`.

Prose checks use the merge base with `origin/main` when available and the
current commit otherwise. Pass `mise run ci:checks -- PROSE_BASELINE_REF`
to reproduce an explicit comparison, such as the previous revision of
a published branch.
Use `mise run ci:profile` on a prepared profiling runner with the repository
ID, run ID, and attempt from the workflow environment. `mise run ci:all`
runs both suites. The guarded benchmark and study tasks run separately.

Native builds inherit the workstation or runner compiler cache. The isolated Verus gate owns its separate proof-toolchain environment. Do not disable Kache as a blanket workaround without diagnosing the actual failure.

Python tooling uses the Mise-pinned Python, uv, Ruff and ty with the root `pyproject.toml` and `uv.lock`. Run `uv sync --locked` after dependency changes. Ruff checks imports, modern syntax, common bugs and simplifications as well as formatting; ty checks every repository Python module against the installed environment. Shell tasks call standalone typed Python modules instead of embedding uncheckable Python blocks.

`check-python-runtime` separately runs the capture/identity/tooling contracts and imports synthetic profiles using the native Perfetto processor. Install the pinned demangler with `mise install --locked cargo:rustfilt` before running the symbol-resolution tests. The runtime gate verifies conversion semantics that static analysis cannot establish, including ELF page-sharing layouts, image-bias validation, sample units and empty profiles.

The site builds from the checked teaching SVGs and verifies the source and output digests in their manifest. The illustrations were made with SheepText. If you have a compatible renderer, pass its path with `mise run site:diagrams -- --binary PATH` to update the SVGs and manifest. The executable tutorial receipts record the checker results.

For engine or interface changes, explain the contract that changes and include an independent reference or a regression case that exercises it.

## Documentation prose

Install the pinned tools with `mise install --locked python vale`, then run
`mise run site:lint`.
The same check runs in CI. It scans maintained Markdown and reStructuredText
and fails on new findings at every severity. The rules live under
`.vale/styles/Personal`. Generated output and third-party notices are outside
the scan.

Existing findings are tracked in `.vale/baseline.json`. Run
`mise run site:lint -- --inventory` to see every finding and its location.
After fixing the prose, run `mise run site:lint -- --prune` to remove resolved
entries, then commit the smaller baseline with the fix. CI rejects new
findings, stale entries and baseline additions. Validation branches compare
against their merge base with `origin/main`. Published `main` compares against
the revision before the push. Both checks cover multi-commit changes.

Reviewers can tune an overly strict rule. Test a case it should flag and a
case it should accept, then run the full inventory again. Explain the rule
change and any resulting baseline removals in review.

## Storage changes

Select the Rust storage mode before elaboration or checked-model construction. Do not add it to wire requests or artifacts. New physical layouts must preserve logical ordering, key evaluation, diagnostics and semantic charges. Carry declared sort metadata into constructors; a set's members cannot establish its universe.

Use property tests for mixed backends, compound ordering, builder failures and malformed public values. Small deterministic fixtures completing within 1,000 work units compare every budget prefix; larger cases use boundary and seeded sampled budgets.

The Verus gate imports shared arithmetic predicates from production and the contiguous-row candidate; its mutation gate must reject compiling counterexamples. State explicitly which local contract is proved; do not describe these contracts as a proof of the whole checker. Candidate unit tests use wider physical types than production, so run ordinary-library integration, release-oracle and WASM/browser checks too.

Before enabling a storage class in Auto, retain three interleaved A/B groups of ten repetitions (three for heavy cases), fresh-process RSS, and separate allocator-profile runs. Preserve exact source, binary, features and tool identities. A class needs at least 10% latency or allocation-traffic benefit on two representative workloads and no repeatable regression above 5% in relevant latency or peak/RSS controls. Keep failed classes Generic and record the result.

## Witness diagrams

The Mermaid witness renderer has golden diagrams in `crates/workbench/tests/mermaid.rs` and laws over generated witnesses in `crates/workbench/tests/mermaid_properties.rs`: deterministic output, each step once in order, text that decodes to its input, one verdict, a shaded last step for a finite counterexample, and a loop around a lasso's tail. Each diagram must parse as the subset of Mermaid the renderer emits. After changing the renderer, also render a generated sample with mermaid-cli:

```sh
MMDC=$(command -v mmdc) cargo test -p model-workbench --test mermaid_properties -- --ignored
```

## Write an executable tutorial

Choose an engineering decision and a reader. State what the reader needs
before starting. For example, a developer who understands a deployment
queue can try [Rollback](models/rollback.md) in a browser without
knowing the modeling language.

Pick two to four things the reader should be able to do afterward.
For Rollback, ask the reader to identify the command that undoes the
rollback, explain what the ordered queue prevents, and detect a passing
check that never exercises delivery.

1. **Ask for a prediction.** Give the reader a small, runnable starting
   point. Let them act before introducing notation or giving the answer.
2. **Inspect one result.** Point to a specific action, state change or
   diagnostic. Show how to reproduce the result with the same inputs.
   Explain what a cutoff leaves open.
3. **Change one decision.** Try the recorded failure against the repair,
   then independently check the repaired design. State the finite scope
   and any scheduling assumptions.
4. **Challenge the guarantee.** Include a deliberate defect. If the
   original check still passes, show how to ask a stronger question.
   Give the reader a way to undo edits and start again.
5. **Try a different problem.** Remove some guidance. Ask for an
   explanation before offering a hint and a worked answer. A reader who
   can spot missing delivery in Rollback might next ask whether a
   queued request can ever finish.

Keep setup instructions in a how-to guide, exact option definitions in
the reference and longer discussions in an explanation. Link to them
where the reader needs them. Preserve links to existing lessons.

### Review a lesson before publishing

Run through the lesson as a new reader. Check that each button, command
and file name matches what the reader sees. Confirm that the explanation
still fits the output after an edit. Distinguish an example transcript
from a result the reader just computed.

- Put repeatable native commands in `scripts/tutorial_cases.py` and
  render them with the `workbench-tutorial` directive. Check exit codes,
  verdicts and the evidence that answers the question.
- For a browser lesson, exercise the visible controls in
  `scripts/check-site.mjs`. Check the important actions or state values
  independently of the exercise definition. Include stale evidence,
  interrupted execution, keyboard use and a usable fallback.
- Run `mise run site:preflight` for strict Sphinx reference checks. Use
  `mise run check:docs` for the native steps, local links and assembled
  site in Chromium and WebKit. Check the
  intended explanation with a reader as well. Passing software tests
  cannot tell you whether the lesson taught the skill.

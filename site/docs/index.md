# Model Workbench

Use a small executable model to challenge a design before implementing it.
Find an execution that breaks a guarantee, replay it, and check what a
proposed fix changes. A completed check applies to the chosen finite
configuration and its assumptions.

Start with the [Rollback walkthrough](models/rollback.md) or
{workbench}`open the browser workbench`. The Rust engine runs on your
machine through WebAssembly, where models and artifacts stay.

```{toctree}
:caption: Tutorials
:maxdepth: 2

getting-started
tutorial
retry-backlog-tutorial
delivery-policy-tutorial
invitation-tutorial
ben-or-tutorial
recording-tutorial
rust-conformance-tutorial
```

```{toctree}
:caption: How-to guides
:maxdepth: 2

how-to
structural-evidence
recording-how-to
check-report-migration
```

```{toctree}
:caption: Reference
:maxdepth: 2

reference
model-language
built-in-functions
report-formats
examples
```

```{toctree}
:caption: Explanations
:maxdepth: 2

foundations
fencing
quorums
two-phase-commit
workshop-claims
order-delivery-review
durable-inbox
session-reads
research
```

```{toctree}
:caption: Contributor guide
:maxdepth: 2

contributing
architecture
performance
map-storage
```

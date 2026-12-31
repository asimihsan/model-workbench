# Model Workbench

## What are you trying to decide?

- **Can a change break a working system?** Run the [Rollback walkthrough](models/rollback.md)
  here. Reproduce an out-of-order upgrade and test a repair. No installation needed.
- **Can I trust a passing check?** [Compare two retry workers](retry-backlog-tutorial.md).
  Find out whether either worker ever finishes a request.
- **Can a larger queue hide duplicate requests?**
  [Test a third queue slot](built-in-functions.md#retry-window)
  and step through a retry.
- **When does a safeguard take effect?** [Investigate a delayed write](fencing.md)
  and identify which promise must survive a restart.
- **Does the implementation match the design?** [Investigate a retry after a crash](recording-tutorial.md)
  using recorded observations.

To try your own design, {workbench}`open the browser workbench` or
[set up the command line](getting-started.md#native-command-line).
The browser runs the checker locally. Each result applies to the selected
finite scope and assumptions.

```{toctree}
:caption: Tutorials
:maxdepth: 1

getting-started
tutorial
retry-backlog-tutorial
garden-tutorial
top-up
delivery-policy-tutorial
invitation-tutorial
ben-or-tutorial
recording-tutorial
rust-conformance-tutorial
```

```{toctree}
:caption: How-to guides
:maxdepth: 1

how-to
structural-evidence
recording-how-to
check-report-migration
```

```{toctree}
:caption: Reference
:maxdepth: 1

reference
model-language
built-in-functions
report-formats
examples
```

```{toctree}
:caption: Explanations
:maxdepth: 1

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
:maxdepth: 1

contributing
architecture
performance
map-storage
```

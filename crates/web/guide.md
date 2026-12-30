# Model Workbench in the browser

[Launch the browser workbench](./) with JavaScript and WebAssembly enabled.
The checker runs locally. Use the [Rollback walkthrough](../docs/models/rollback/index.md)
to reproduce a failure without installing tools.

Choose a model, scenario and property, then select **Run check**.
Inspect the result and replay a failure against the same source.
For a passing invariant, **Check coverage** shows which conditions were
exercised. A cutoff leaves the question unresolved.

A saved configuration restricts the next query to that design. Clear the
pin before searching for alternatives. A replay explains one execution.
Check the proposed repair independently within its stated scope.

- [Worked examples](../docs/examples/index.md)
- [Task guides](../docs/how-to/index.md)
- [Language and interfaces](../docs/reference/index.md)

## Browser agents

On browsers exposing `document.modelContext`, the top-level application
offers two experimental WebMCP tools. Both use only explicitly supplied
input. They cannot read your editor, pins, files or previous results.
Your agent receives the result. Share only models you may send to that
agent.

- `model_workbench_describe` takes `source` and lists declared scenario
  and property pairs. It does not validate every expression.
- `model_workbench_check` takes `source`, `scenario`, `property` and a
  decimal string `work_limit` from `"0"` to `"5000000"`. It checks the
  selected pair by ordinary exhaustive checking in a separate worker.

The source limit is 256 KiB of UTF-8. Each selection name may use 64 KiB.
The response limit is 64 KiB. Responses omit raw traces and witnesses.
A checked outcome describes only the finite scope in the response.
A cutoff, diagnostic, output limit, timeout, cancellation or unavailable
worker gives no definitive conclusion. Only one tool call can run at
a time. Other calls return `busy`. A worker times out after 30 seconds.

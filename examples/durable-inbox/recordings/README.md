# Compare observed deliveries with the atomic design

These inputs come from the public Durable Inbox SQLite experiment at
[`949e4a54`](https://github.com/asimihsan/model-workbench/commit/949e4a543c1b8eb04d67345a56d116bcc4df8db2).
Use the adjacent `durable_inbox.model`, scenario `Safe`, and the exact
`mapping.json` bytes. Run `mise run conformance:inbox` to capture fresh
observations with the current implementation revision.

| Recording | What to look for |
| --- | --- |
| `atomic.recording.json` | Seven commands agree with the model, including a retry. |
| `volatile_after_restart.recording.json` | Command two applies the effect without storing the marker. This is visible before the restart. |
| `observation_timeout.recording.json` | Capture stopped early. The missing evidence leaves the run unresolved. |

A match covers just the recorded observations. Check the invariant
separately to explore the model beyond that execution.

The separate `operation.mapping.json` and `operation.recording.json` pair
comes from the completed SQLite delivery in the operation recording
experiment. Choose `Split` and an operation mapping. Two commands correspond
to three model actions. Delivery includes both `apply` and `recordMarker`.

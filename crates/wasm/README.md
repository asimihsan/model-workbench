# Portable JavaScript binding

This crate adapts the portable Workbench facade to JavaScript. It owns no parser, evaluator, search, file access, or replay logic. The exported `execute(requestJson)` function returns a JSON response string.

```javascript
const { execute } = require('./model_workbench_wasm.js');
const result = JSON.parse(execute(JSON.stringify({
  operation: 'check',
  source: modelSource,
  scenario: 'inferred',
  property: 'VersionClash',
  options: { generation: 'auto', work_limit: '5000000' }
})));
```

Requests use `check`, `check_pinned`, or `replay`. A pinned check takes the saved configuration JSON as its `instance` string. Replay takes trace JSON as its `trace` string. A successful replay returns `trace_sha256`, the SHA-256 digest of the exact trace string’s UTF-8 bytes. Checks return `instance_artifact` and `trace` strings when evidence is available, together with the result, selected engine, coverage, statistics, and concrete values. These strings are the same artifacts produced by the Rust library and CLI.

`options.symmetry` accepts `{keys: ['name', 'version']}` for certified structural representative searches. Unsupported requests return a diagnostic rather than silently weakening coverage. Every work limit and every `u64` statistic is a canonical decimal string; use JavaScript `BigInt` to inspect exact values. Numeric work limits are rejected. Source, configuration, trace, semantic-work, and wire-size limits apply in the shared facade. The wire request and response cap is 64 MiB; configuration and trace caps are independently 16 MiB.

Responses are either `{ok: true, report: ...}` or `{ok: false, error: {kind, message, span}}`. A semantic cutoff is a successful check response with outcome `cutoff`. Parser diagnostics, unsupported policies, invalid artifacts, and replay failures use the error response.

Run `mise run check-wasm` to build offline, generate the Node bindings with locked wasm-bindgen 0.2.130, and compare actual JavaScript execution against native facade results. The gate covers generation, save/load, pinned behavior, finite and lasso replay, diagnostics, limits, and integers through `u64::MAX`. It requires the locked dependencies to have been fetched first.

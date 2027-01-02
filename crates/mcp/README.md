# Model Workbench MCP server

Build from the repository root with
`cargo build --locked --release -p model-workbench-mcp`. Configure your local
MCP client to launch `target/release/model-workbench-mcp` over stdio with no
arguments. On Windows use `model-workbench-mcp.exe`.

The server exposes the 23 operations in the WebMCP registry. Provide the complete
UTF-8 model as `source`. Use decimal strings for work allowances. Replay takes
exact trace text from a check with `include_trace` enabled. A cutoff leaves the
property inconclusive. The server accepts one active engine operation at a time
and uses a fresh engine session for every call.

Run `cargo test --locked -p model-workbench-mcp` to exercise the server with the
bundled Rollback example.

The native server returns the engine's report envelope in MCP structured
content. It retains WebMCP's batch selection, per-row results and work limits.
The native stdio input frame limit is 32 MiB and the tool result limit is
4 MiB. Batch rows share a 64 KiB serialization allowance.

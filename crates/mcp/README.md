# Model Workbench MCP server

Build from the repository root with
`cargo build --locked --release -p model-workbench-mcp`. Configure your local
MCP client to launch `target/release/model-workbench-mcp` over stdio with no
arguments. On Windows use `model-workbench-mcp.exe`.

The server exposes describe, check, replay and contrast. Provide the complete
UTF-8 model as `source`. Use decimal strings for work allowances. Replay takes
exact trace text from a check with `include_trace` enabled. A cutoff leaves the
property inconclusive. The server accepts one active engine operation at a time
and uses a fresh engine session for every call.

Run `cargo test --locked -p model-workbench-mcp` to exercise the server with the
bundled Rollback example.

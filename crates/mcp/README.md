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

## Skills and documentation

Clients that negotiate the MCP Skills extension can discover the bundled
`model-checking` skill and read its original Markdown files. The manifest
contains a digest and byte size for each file.

The read-only `search` and `fetch` tools work over ordinary MCP tool calls.
Search covers tutorial and reference sections, the modeling skill, and exact
source for the checked example catalog and additional tutorial models. Each
result has a citation URL. For a fetched `model/source` result, pass `text`
unchanged to `model_workbench_describe`, then check the desired declared
scenario and property. The catalog is built into the binary and works offline.

For local Claude Code, register the built executable with
`claude mcp add --transport stdio model-workbench -- /absolute/path/to/model-workbench-mcp`.
Claude Code 2.1.331 or later supports MCP-served skills. The same `search` and
`fetch` tools are intended for ChatGPT through the hosted MCP endpoint.

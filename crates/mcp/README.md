# Model Workbench MCP server

Build from the repository root with
`cargo build --locked --release -p model-workbench-mcp`. Configure your local
MCP client to launch `target/release/model-workbench-mcp` over stdio with no
arguments. On Windows use `model-workbench-mcp.exe`.

The server exposes **25 tools**, including all 23 modeling operations in the
WebMCP registry and two documentation tools. Both transports expose the same
catalog.

| Purpose | Tools |
| --- | --- |
| Find documentation and examples | `search`, `fetch` |
| Describe a model and run checks | `model_workbench_describe`, `model_workbench_check`, `model_workbench_check_all`, `model_workbench_check_recording`, `model_workbench_check_reduced_safety`, `model_workbench_check_verified` |
| Inspect properties, fairness, and reductions | `model_workbench_inspect_property`, `model_workbench_inspect_fairness`, `model_workbench_inspect_reduction` |
| Compare scenarios and assumptions | `model_workbench_compare_scenarios`, `model_workbench_compare_fairness`, `model_workbench_contrast`, `model_workbench_relax_fairness` |
| Examine coverage | `model_workbench_invariant_coverage`, `model_workbench_pending_coverage` |
| Continue or shorten recorded behavior | `model_workbench_continuation_check`, `model_workbench_continuation_choices`, `model_workbench_recording_continuation`, `model_workbench_recording_response`, `model_workbench_shorten_loop` |
| Replay behavior and resolve bundles | `model_workbench_replay`, `model_workbench_replay_diagram`, `model_workbench_resolve_bundle` |

Tools that take `source` accept up to 256 KiB of exact UTF-8 model text.
`model_workbench_resolve_bundle` takes an `entry` ID and up to 2 MiB of exact
bundle JSON in `bundle`. Use decimal strings for work allowances. Replay takes
exact trace text from a check with `include_trace` enabled. A cutoff leaves the
property inconclusive. The server accepts one active engine operation at a time.

Run `mise run check-mcp` or `cargo test --locked -p model-workbench-mcp` to
verify tool discovery and exercise the bundled Rollback example.

Modeling tools return the engine's report envelope in MCP structured
content. The serialized modeling result limit is 4 MiB. Batch checks
allow up to 32 rows, 5,000,000 units of total requested work, and 64 KiB
of combined serialized row results. The stdio input frame limit is 32 MiB.

## Skills and documentation

Clients that negotiate the MCP Skills extension can discover the bundled
`model-checking` skill and read its original Markdown files. The manifest
contains a digest and byte size for each file. The server also lists the four
files as standard MCP resources, whose contents clients can read by URI.

- `skill://model-checking/SKILL.md`
- `skill://model-checking/references/outcomes.md`
- `skill://model-checking/references/verification.md`
- `skill://model-checking/references/review.md`

The read-only `search` and `fetch` tools work over ordinary MCP tool calls.
Search covers tutorial and reference sections, the modeling skill, and exact
source for the checked example catalog and additional tutorial models.
`search` accepts a `query` of up to 512 UTF-8 bytes and returns up to eight
results. Pass a result's `id` to `fetch`. Both tools return citation URLs. For a fetched `model/source` result, pass `text`
unchanged to `model_workbench_describe`, then check the desired declared
scenario and property. The catalog is built into the binary and works offline.

For local Claude Code, register the built executable with
`claude mcp add --transport stdio model-workbench -- /absolute/path/to/model-workbench-mcp`.
[Claude Code 2.1.331 or later](https://code.claude.com/docs/en/skills#skills-from-mcp-servers)
supports MCP-served skills.

## Private HTTP transport

On Unix, launch the binary with `--unix-socket ABSOLUTE_PATH` to serve
Streamable HTTP at `http://localhost/mcp` over that socket. The transport
accepts request bodies up to 4 MiB and requires its local forwarding token in
the `X-Mcp-Local-Token` header. Set `MODEL_WORKBENCH_MCP_TOKEN_FILE` to the token
file or have systemd provide `mcp-local-token` in `CREDENTIALS_DIRECTORY`.

For ChatGPT, run the OpenAI tunnel client alongside the server and configure
it to forward to the Unix socket. Add the tunnel as a custom MCP plugin in
the target workspace. [Connect a private MCP server with Secure MCP Tunnel](https://developers.openai.com/api/docs/guides/secure-mcp-tunnels).

To build a Linux x86-64 musl package, run `mise run package-mcp -- /path/to/output`.
Forgejo packages builds on `main` and `validation/mcp-artifact/**` with
the binary, source revision, target triple, and SHA-256 checksums.

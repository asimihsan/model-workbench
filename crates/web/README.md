# Browser workbench

The Leptos CSR crate owns browser presentation and input state. It has no dependency on the Workbench facade or core. The separate `model-workbench-wasm` bundle executes synchronous model operations in a dedicated module Worker. The main thread uses the engine's JSON gateway and declaration metadata; it never evaluates a model.

The build adapts the Rust template's no-Trunk approach and SheepText's small CodeMirror/Worker bridge pattern. New image-generated concepts were explicitly excluded from this delivery.

```sh
mise run web:build
mise run web:dev
mise run web:test
```

`web:build` uses the locked Cargo dependencies, wasm-bindgen 0.2.130, Node 26, and Bun 1.4.5. The checked Bun lock pins CodeMirror and Playwright. It stages `target/web`, including both WASM products, the editor bridge, the checked example catalog/source bytes, and a build manifest with revision and artifact hashes. `WORKBENCH_BUILD_REVISION` can supply the enclosing static site's revision identity. The entire directory can be mounted under `/workbench/` or any other trailing-slash path without changing source URLs.

`web:dev` serves that standalone bundle on `127.0.0.1:4173`. Documentation navigation belongs to the enclosing static site, which the parent site build assembles separately. `WORKBENCH_WEB_PORT` changes the port.

`web:test` checks native UI state, Unicode byte-offset mapping, the production build, and real Chromium/WebKit workflows. It generates native gateway receipts and compares all of them against the actual browser Worker. The suite also tests the bundled examples, configuration workflows, finite/lasso replay, input invalidation, imports, exact large work limits, cancellation, a real non-yielding search's 30-second watchdog, worker-loading recovery, keyboard operation, mobile layout, and nested mounts. Browser plugin/browser skill was unavailable in this session; regular Playwright is the explicit automated validation path.

Install missing browser binaries with `PLAYWRIGHT_SKIP_BROWSER_GC=1 bunx playwright install chromium webkit` from `crates/web/bridge`. That setting preserves browser versions cached for other projects. The default QA server listens on port 4791; set `WORKBENCH_BROWSER_BASE_URL` to target an already-served bundle instead. A separate existing server must also supply the nested mount for the subpath test.

## Input and evidence contract

A request captures source, selected scenario/property, search policies, exact decimal work limit, configuration pin, and replay trace. Every input change increments a revision, invalidates displayed evidence, and terminates active work. Request IDs and the complete immutable snapshot guard response admission. Source edits debounce declaration metadata for 500 ms; checks run only when requested.

A cancelled or timed-out Worker produces a browser transport status, never a semantic cutoff. Initialization, protocol, and JavaScript bridge failures stay visible and can recover without losing the editor text. The synchronous engine offers neither live work progress nor resumable searches.

Configuration pins retain the editor source identity at load time. Editing source does not silently discard a pin or switch to generated checking. Imported files remain browser-local and are semantically validated when used; source/configuration/trace byte limits are checked before reading oversized files. Engine diagnostics use UTF-8 offsets, which the CodeMirror adapter converts to UTF-16 positions.

Large artifacts and engine responses use shared ownership in UI state, so reactive reads do not clone complete 16 MiB files. Witness navigation renders a small window of steps and the selected state's values. Raw source and artifact content is rendered as text, never injected as HTML.

## Reading a model and its evidence

Each bundled example includes a shared `guide` in `examples/catalog.json`. The workbench shows its purpose and explains the currently selected scenario and property before the source. Six expandable sections move from state and actions through assumptions, evidence interpretation, nonclaims and public references. The documentation uses the same metadata; neither interface guesses semantics by parsing DSL text.

A configuration fixes constants such as a dependency graph or quorum membership. Variables describe the changing state. A named action is one permitted atomic transition between states. Invariants ask about every reachable state; reachability asks for one finite execution; instance queries ask for one static configuration; temporal checks ask about admitted executions under explicit fairness assumptions. A lasso is an executable prefix and repeatable loop, not a performance timeline.

Results explain what completed exploration, a found witness and cutoff mean. Replay checks a saved execution against the source; it does not replace exhaustive exploration. These are bounded model results, with visible assumptions and excluded behavior. The references supply conceptual background and research provenance, not a claim that a toy model verifies a book, paper or production deployment.

Catalog guides use `purpose`, paragraph lists `state`, `actions`, `assumptions`, `nonclaims`, named `scenarios` and `properties` (`name`, `explanation`), `outcomes` (`exhausted`, `found`, `cutoff`) and `references` (`title`, `url`, `context`). All descriptions are plain text; the UI renders escaped text and public bibliography links. Source bytes remain unchanged. Imported or edited sources receive generic guidance rather than an inherited example-specific explanation.

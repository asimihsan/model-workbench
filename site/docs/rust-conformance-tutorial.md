# Check a Rust inbox with Cargo tests

A worker accepts a payment, crashes and forgets which requests it
already processed. The effect log survives. When can you first tell
that something went wrong if you can read only replies and the log?

Follow request `First` through the five commands in the saved regression.

1. Submit the request.
2. Deliver it.
3. Crash the worker.
4. Restart it.
5. Deliver the same request again.

Predict the number of effects after each command. Try again with
a worker that keeps its duplicate markers across restarts. Both
workers reply `accepted` to every command in this schedule. Would
checking only the replies catch a second charge?

## Compare the two workers

Choose the first command where you expect the logs to differ. Workbench
checks both recordings against the same `Safe` design in your browser.
The recordings come from the Rust test below. The browser runs the
model checker. It does not run Cargo or start a payment service.

```{raw} html
<section id="rust-lab" aria-label="Compare Rust inbox recordings" hidden>
<label>First different effect count
<select id="rust-guess">
<option value="">Make a prediction</option>
<option value="1">1 · Submit</option>
<option value="2">2 · Deliver</option>
<option value="3">3 · Crash</option>
<option value="4">4 · Restart</option>
<option value="5">5 · Retry</option>
<option value="never">No difference</option>
</select></label>
<button type="button" id="rust-run">Check both workers</button>
<button type="button" id="rust-stop" hidden>Cancel</button>
<p role="status"></p>
<div tabindex="-1" id="rust-result" hidden></div>
</section>
```

Inspect the inputs for yourself. Both the {download}`faulty worker
<rust-inbox-volatile-v1.json>` and the {download}`repaired worker
<rust-inbox-repaired-v1.json>` use the same {download}`model
<durable_inbox.model>` and {download}`observation mapping
<rust-effects.json>`. The mapping exposes effects but leaves the
duplicate markers hidden. Why can a worker lose a marker before
you see any difference?

## Run the regression

From a checkout of Model Workbench, use the pinned Rust toolchain and run:

```sh
cargo test --locked --manifest-path examples/rust-conformance/Cargo.toml
```

Look for `saved_retry_regression_detects_and_explains_the_first_duplicate_effect`.
Why does that test pass even with a faulty worker?

```{raw} html
<details><summary>Compare your predictions with the regression</summary>
<p>The faulty worker produces 0, 1, 1, 1, 2 effects. The repaired worker
produces 0, 1, 1, 1, 1. Both accept the retry. Only the faulty worker
applies it again. The recording labels two or more effects as
<code>Repeated</code>. The test also checks the exact log directly.
It requires Workbench to detect this discrepancy
and then accept the repaired run. Either mistake fails the test.</p>
</details>
```

In `examples/rust-conformance/src/lib.rs`, find the line that clears
the markers. Which command loses information? Which later command makes
that loss visible to this test?

The inbox is a separate Cargo package. Its source uses only the standard
library. Its test dependencies use Workbench's public recording API and
the conformance crate's schedule reducer. The manifest uses path
dependencies on this checkout.

The regression starts with seven commands. It submits and delivers two
requests, crashes the worker, restarts it, and retries the first
request. The fault appears at command seven. The effect log contains two
entries for the first request, and the model allows only one. The
reducer removes the unrelated request to leave a five-command schedule.
The test runs that schedule again with durable markers. The repaired run
matches all five observations and has one effect for the first request.

The worker models a crash in memory. The adapter observes the public
reply and counts identities in the effect log. The marker set is
internal to the worker, so this test exposes the fault when the duplicate
effect appears after restart. The
[SQLite recording tutorial](recording-tutorial.md) observes persistent
storage and can detect a split write earlier.

## Save and check the recordings

Use a new directory for the original, minimized, and repaired recordings:

```sh
evidence=$(mktemp -d)/rust-inbox
mise run conformance:rust -- "$evidence"
```

Recheck the minimized recording with [the CLI from your checkout](getting-started.md#session-cli).

```sh
status=0
model-workbench check-recording examples/durable-inbox/durable_inbox.model \
  --scenario Safe --mapping "$evidence/mapping.json" \
  --recording "$evidence/minimized.recording.json" || status=$?
test "$status" -eq 1
```

The report identifies command five as the first disagreement. Check the
fixed worker with the same commands:

```sh
model-workbench check-recording examples/durable-inbox/durable_inbox.model \
  --scenario Safe --mapping "$evidence/mapping.json" \
  --recording "$evidence/repaired.recording.json"
```

The repaired recording matches and the command exits successfully.
Keep the model, mapping, and schedules with the test so you can rerun
it when the implementation changes.

## Adapt the pattern

Put your application behind caller-facing commands and observe its
replies and effects after each command. In this example, the adapter
sends `deliver`, which can map to a first delivery or a duplicate.
The worker chooses which effect actually occurs.

The tests also cover a deadline at a command boundary, a missing
observation, and an exhausted verification budget. Each leaves the
result unresolved. A matching recording describes one observed
execution. Check the model's invariant separately to establish what
the design permits across its declared scope.

## Check that a recovery happened in the same execution

Suppose an event can be lost, then learned from either a replay or a
snapshot. Finding a run in which an event is lost and another run in
which it is visible does not exercise replay recovery.

Use a model session to verify a prefix and look for the ordered actions
on one identity. In the event recovery fixture, the pattern selects
`dropEvent(event)`, `requestReplay(event)`, and `showReplay(delivery)`
for the atom `Event.Alpha`. The last parameter has a different name and
uses the same identity. A snapshot that makes Alpha visible does not
match that pattern.

With the pinned toolchain, run the ordered-history tests:

```sh
cargo test --locked -p model-workbench --features model-session-study \
  --test action_history
```

The tests call `SessionInstance::match_action_history`. A match returns
the one-based transition positions in the verified prefix. The prefix
can include intervening actions and named actions that leave the state
unchanged. When observation stops early without a match, the result is
unresolved. A fully observed prefix without a match establishes absence
only in that prefix. Use a separate search to ask whether a matching
execution is reachable in the model.

A replay action can also run after a snapshot has already made Alpha
visible. To check that the replay transition added Alpha to `visible`,
call `SessionInstance::match_action_history_with_membership` with a
`HistoryMembershipChange` for stage three, variable `visible`, and
direction `MembershipDirection::Added`. This compares membership just
before and after the matched action. The same pattern then rejects a
replay that leaves Alpha visible without changing the set. The report
describes the observed change within that verified prefix.

A sequence of matching actions can still cross two recovery attempts.
In the same fixture, `forgetDrop(event)` removes an outstanding event.
If a new drop follows, an earlier replay request belongs to the old
attempt. Use `SessionInstance::observe_history` when the claim depends
on what remains true between selected actions.

The `action_history` tests include an observer that resets when Alpha
leaves `dropped`. It records a recovery only when replay both follows
a request in the current attempt and adds Alpha to `visible`.
Dropping an already outstanding Alpha leaves the current attempt in
place. Forgetting Beta leaves Alpha's attempt in place.

| Supplied execution for Alpha | Recovery observed |
| --- | --- |
| Drop, request, forget, drop, replay | No |
| Drop, request, forget, drop, request, replay | At step 6 |
| Drop, request, snapshot, replay | No |

This checks one observed recovery attempt against the model. To
correlate an actual reply with a particular network request, include a
request or attempt identifier in the model and observations.

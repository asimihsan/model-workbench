# Find a duplicate effect after a restart

Suppose your service charges an order when it receives a request. The
client may send the same request again if it loses the reply. The
receiver needs to remember that it already applied the charge, even
after a crash. It can save a marker under the request identity alongside
the charge.

In Durable Inbox, a SQLite row stands for the charge. You will record a
receiver that writes the row and marker separately. Then you will check
where that run first disagrees with a model that requires one transaction
for both writes.

## Capture what the receiver did

Run these commands from the repository root on Linux or macOS. Install
Rust and use the Python version pinned in `mise.toml`, with SQLite
support. The harness uses a process signal to force the crash.

```sh
revision=$(git rev-parse HEAD)
MODEL_WORKBENCH_REVISION="$revision" cargo build --locked --release -p model-workbench-cli
cli="${CARGO_TARGET_DIR:-target}/release/model-workbench"
model=examples/durable-inbox/durable_inbox.model
evidence=$(mktemp -d)
python3 -B examples/durable-inbox/conformance/recording_cases.py \
  --revision "$revision" > "$evidence/capture.json"
python3 -B scripts/export_recordings.py inbox --revision "$revision" \
  --source "$model" --capture "$evidence/capture.json" \
  --output "$evidence/normalized" --workbench "$cli"
mapping="$evidence/normalized/mapping.json"
```

The capture starts real receivers with fresh databases. The caller
submits `First` and asks the receiver to deliver it. In the split-write
case, the receiver commits the effect before it writes the marker.
The harness terminates the process during that gap, starts it again,
and asks it to deliver `First` again. A separate database connection
finds two application rows for `First` after the retry.

The exporter retains the raw capture and writes a separate file for
each model comparison. Its manifest binds the original capture, mapping,
normalized recordings and check reports by digest.

## Find the first disagreement

Check the split-write recording against the `Safe` scenario. Its model
expects the effect and marker to commit together.

```sh
status=0
"$cli" check-recording "$model" --scenario Safe --mapping "$mapping" \
  --recording "$evidence/normalized/same_split_recording_against_atomic.recording.json" \
  || status=$?
test "$status" -eq 1
```

The result says `Recording mismatch at step 2 (deliver).` The receiver
already has one application row and its durable marker set is empty.
The recording labels that observation `effect_committed`. An atomic
write should record `applied` and include `First` in the marker set.
These labels describe what the test harness observed before a client
acknowledgment. It also uses `checkpoint` to mark submit, crash, and
restart observations. The comparison detects the split before the
restart exposes its consequence.

To inspect the saved comparison in the browser, first open
`durable_inbox.model`. Under **Implementation recording**, open
`same_split_recording_against_atomic.recording.json` with **Open
recording** and `same_split_recording_against_atomic.check.json` with
**Open recording check report**. The view opens at command 2 and shows
the observed reply and an expected example. Choose **Previous
observation** to see the submit command that led to it.

Save the observations before the mismatch and through it as two
separate recordings. Check each downloaded file with the same model,
scenario, and mapping.

```sh
status=0
"$cli" check-recording "$model" --scenario Safe --mapping "$mapping" \
  --recording "$prefix_file" --json > "$prefix_file.check.json" || status=$?
test "$status" -le 1
```

Set `prefix_file` to the download you want to verify. The first file
ends after submit and matches. The second also includes the delivery
and repeats the disagreement at command 2, returning exit code 1.
Open the selected prefix and its new report together in the browser.
Keep the original capture and report for the full investigation.

To ask what the design permits with the recorded assignment, select
**Use recorded configuration**, then **Run check**. Workbench loads the
recording's scenario and property and runs a pinned exhaustive check.
For the atomic inbox model, the check holds for `Safe` even though the
imported split-write recording disagrees with that design at command 2.

The CLI and browser use the same recording format. The browser checks that
the report belongs to the recording and model source you opened. It displays
the saved result. For a match, step through one compatible model path
alongside the implementation observations. To verify the recording
again, use `check-recording` with the model and observation mapping.

## Check the repair and explain the old run

The durable receiver commits the effect and marker together. Check
the new capture against the same `Safe` scenario, then ask whether the
`Split` model can explain the original run.

```sh
"$cli" check-recording "$model" --scenario Safe --mapping "$mapping" \
  --recording "$evidence/normalized/atomic.recording.json"
"$cli" check-recording "$model" --scenario Split --mapping "$mapping" \
  --recording "$evidence/normalized/split_schedule.recording.json"
```

The durable recording matches after seven commands. Its retry after
restart has one application row for `First`. The last two commands
submit and deliver `Second`, showing that the restarted receiver can
still apply a new request. The original recording also matches under `Split` after five commands because that scenario
permits the two separate writes. Independently check whether `Split`
satisfies the at-most-once invariant.

```sh
status=0
"$cli" check "$model" --scenario Split --property AtMostOnce || status=$?
test "$status" -eq 1
```

The model check reports a violation. A recording match establishes that
the model permits a particular run. The invariant check looks for a
modeled execution that applies a request twice.

Open the atomic recording and its report in the browser. Move to the
submit command and select **Save observations through this position**.
Run `check-recording` with `Safe` and the original mapping on the new
file. The prefix matches after one command. It ends before delivery,
so it establishes that the model permits the observed submission.
The original report still describes all seven commands.

Keep the raw capture, mapping and reports with the regression. To
instrument another receiver, follow the
[SQLite adapter guide](recording-how-to.md).

# Find a duplicate effect after a restart

A client retries a charge after the receiver crashes. You see two
charges for the same request. When did the receiver first depart from
the design? Could you detect the mistake before the retry?
[Check all three recordings](#investigate-a-saved-run-in-the-browser) here, then inspect the commands in Workbench.

## Investigate a saved run in the browser

Each charge here is a row in a SQLite database. A second row, the
marker, tells the receiver to skip a request it has already processed.
The `Safe` design commits the charge and marker together.

Predict what happens if a receiver stores the charge and crashes
before it writes the marker. A and C show the same five commands under
different designs. B shows the repaired receiver. Can a recording
match its design even when the customer pays twice?

```{raw} html
<section id="inbox-lab" aria-label="Compare recorded deliveries" hidden>
<button type="button" id="inbox-run">Check all three recordings</button>
<button type="button" id="inbox-stop" hidden>Cancel</button>
<p role="status"></p>
<ol id="inbox-detail" tabindex="-1" hidden></ol>
</section>
```

### Inspect the commands one at a time

1. {workbench}`Open Durable Inbox <durable-inbox#recording-heading>`.
   Choose **Check A · Safe**. Workbench runs the recorded commands
   against the model in your browser. Which command first disagrees?
   Compare the observed reply with the expected example.
2. Choose **Previous observation** to see the last matching command.
   Return with **Next observation** and choose **Save observations
   through mismatch**. Keep that short recording as a regression case.
3. Choose **Check B · Safe**.
   Start at the initial observation and choose **Next observation**
   five times. What reply did the receiver give on retry? In
   `applications`, read the count for `First`.
4. Choose **Check C · Split**. These are the same five observations
   as A checked against `Split`, which lets the receiver commit the charge
   separately. Advance to command 5 and compare the count for `First`
   with case B. If this recording matches, is that design safe?
5. Choose **Use recorded configuration**. Confirm `Split` and
   `AtMostOnce`, then choose **Run check**. Replay any violation.
   A cutoff leaves the design question open.

```{raw} html
<details><summary>Explain the first disagreement and the repair</summary>
<p>In A the second command commits the charge without the marker.
The reply is <code>effect_committed</code> where Safe expects
<code>applied</code>. A crash and retry expose the duplicate later.
In B the repaired receiver commits both rows together and reports
<code>deduplicated</code> at command 5. The count stays at Once.
All seven commands match.</p>
<p>C shows Repeated for First at command 5. It matches all five commands
because Split permits the gap.
The separate model check finds a violation of AtMostOnce. An
implementation can follow its design exactly and still charge twice.</p>
</details>
```

Choose **Check interrupted capture**. A timeout left the next reply
unknown. Why would counting this run as a match hide a potential defect?

### Save and independently check the observations

Choose **Check A · Safe** again. With the default work limit, look for
**Reproduced saved report A**. The browser ran the check and compared
every field with the saved result, including the work count. Why does
reproducing this report still mean the receiver disagreed with its design?

The same comparison runs for B and C. If you change the work limit,
Workbench shows the fresh result without comparing it with the saved
report. Choose **Save recording check** to keep your own copy.

### Optional files for independent review

For offline review, download the {download}`inbox model <durable_inbox.model>`
and the recording and report for the case you want. The files come from
[the same tested revision](https://github.com/asimihsan/model-workbench/commit/14b2657a8f9f26082d1e61023cf5c0fce5162d46).
A recording contains observations. A report contains the result of
checking them against a particular model and scenario.

| Case | Observations | Saved result |
| --- | --- | --- |
| A | {download}`Recording A <inbox-sample/a.recording.json>` | {download}`Report A <inbox-sample/a.check.json>` |
| B | {download}`Recording B <inbox-sample/b.recording.json>` | {download}`Report B <inbox-sample/b.check.json>` |
| C | {download}`Recording C <inbox-sample/c.recording.json>` | {download}`Report C <inbox-sample/c.check.json>` |

To inspect a saved pair, {workbench}`open the inbox model <durable-inbox#recording-heading>`. Use **Open recording** and **Open recording
check report**.
This verifies file associations. **Run check** explores the design.
To check your own recording, select its scenario, open the recording and
choose **Open mapping**. Select **Observation** for one action per command
or **Operation** for a command that can span several actions. Choose
**Check recording using** the selected scenario. This starts a new
check. The scenario beside a completed result identifies the design
used for that result.

For an independent CLI check, download the
{download}`observation mapping <inbox-sample/mapping.json>`. [Set up the CLI](getting-started.md#session-cli),
then run this command in the directory containing the downloads. The
expected mismatch exits with status 1.

```sh
model-workbench check-recording durable_inbox.model --scenario Safe \
  --mapping mapping.json --recording a.recording.json
```

### What survives a retry?

> To make a request idempotent through several hops of network
> communication, it is not sufficient to rely on a transaction mechanism
> provided by a database. You need to consider the *end-to-end* flow of the
> request.

Martin Kleppmann and Chris Riccomini,
[*Designing Data-Intensive Applications*, second edition](https://www.oreilly.com/library/view/designing-data-intensive-applications/9781098119058/),
O’Reilly, 2026, chapter 13, “Uniquely identifying requests.”
Excerpt © 2026 Martin Kleppmann and Chris Riccomini. All rights reserved.

The charge row still names the request after a crash. The receiver checks
the inbox marker to recognize retries. If the marker is missing, the
receiver treats the retry as new work. These SQLite runs show both writes
separately and compare them with a single atomic commit.

Suppose the caller creates a new request ID after every timeout.
Which duplicate could this receiver still recognize?

For the database side of the comparison, see chapter 8, “Exactly-Once
Message Processing Revisited.” Compare the scope of that transaction
with the request identity in chapter 13, “Duplicate suppression.”

## Capture what the receiver did

To reproduce the experiment from scratch, capture a receiver that
writes the row and marker separately and one that commits both together.
Use a new directory for this run so you keep the original evidence.

Run these commands from the repository root on Linux or macOS. Use the
Python version pinned in `mise.toml`, with SQLite support. The harness
uses a process signal to force the crash.

Use a Workbench CLI built from the same revision as your checkout. If
you already have one installed, set `WORKBENCH_CLI` to its absolute path.
Otherwise, install Rust and let the setup build the CLI.

```sh
revision=$(git rev-parse HEAD)
if [ -n "${WORKBENCH_CLI:-}" ]; then
  cli="$WORKBENCH_CLI"
else
  MODEL_WORKBENCH_REVISION="$revision" cargo build --locked --release -p model-workbench-cli
  cli="${CARGO_TARGET_DIR:-target}/release/model-workbench"
fi
printf 'Checkout revision %s\n' "$revision"
"$cli" --version
```

If the CLI shows a different revision or `unknown`, select or build a
matching CLI before capturing the runs.

```sh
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

## Check one command that spans two writes

Suppose the caller sees one delivery and one acknowledgement. The
receiver still commits the effect and marker in two separate writes.
An operation mapping lets Workbench look for those modeled actions
between the caller's observations. The recorder supplies the command,
reply and database readings. It does not prescribe the modeled path.

Use the CLI selected above and run the same delivery against three fresh
SQLite databases. Predict which acknowledgement can be explained by a
completed delivery, then compare the reports.

```sh
for case in complete missing-marker interrupted; do
  PYTHONPATH=scripts python3 -B examples/durable-inbox/conformance/record_operation.py \
    --case "$case" --output "$evidence/$case" --workbench "$cli"
done
```

Each directory includes the operation mapping, recording, independent
SQLite readings and the native report. The script exits successfully
when Workbench's result names the recorded design and matches the
corresponding SQLite control.

| Capture | Workbench result |
| --- | --- |
| Both writes finish and the caller receives the acknowledgement | Matched. Two external commands explain three original model actions. |
| SQLite omits the marker insert and the caller receives the acknowledgement | Mismatch at external command 2. The completed operation requires a marker for this request. |
| The receiver crashes after the effect commits, before any reply | Unresolved at external command 2, the next position after the last captured command. |

Read `mapping.json` in the completed case. The delivery starts with
`apply`, permits one internal `recordMarker` for the same request and
finishes when `pending` becomes `Idle`. The independent read in
`sqlite-observations.json` shows the effect before the marker, then both
writes at the acknowledgement boundary. Workbench uses that last
observation to check the completed delivery. Capture the completed
operation again in a new directory, this time with no internal steps
allowed.

```sh
PYTHONPATH=scripts python3 -B examples/durable-inbox/conformance/record_operation.py \
  --case complete --internal-steps 0 --output "$evidence/budget" --workbench "$cli"
```

Open `$evidence/budget/check.json`. The capture completed, and Workbench
reports command 2 as `unresolved` with reason `budget`.
For longer recordings, the [operation limits](reference.md#operation-mappings)
also include a total of 256 modeled steps across all commands.

The interrupted recording ends after the sender checkpoint. The SQLite
readings show what happened during the attempted delivery. The recording
check only assesses the captured prefix.

Recheck the completed recording and show the modeled actions grouped
by external command.

```sh
case_dir="$evidence/complete"
"$cli" check-recording "$case_dir/inbox.model" --scenario Split \
  --operation-mapping "$case_dir/mapping.json" --recording "$case_dir/recording.json" \
  --explain-path
```

The command headers show the recorded call, request and reply. The
second call, `deliver`, has two modeled steps, `apply` followed by
`recordMarker`, for the same request. To see the state after each
modeled action, open the generated `inbox.model`, `recording.json`
and `check.json` in the browser workbench and advance to command 2.

If your model declares a response property in the recorded scenario,
**Observe response** replays the saved model path before checking the
obligation. A response can trigger between two modeled writes in one
caller command. The observation reports model state positions, so
those positions can advance faster than the recording's command count.

A match explains the captured commands under `Split`. The design can
still allow a crash and retry that charges twice, which is a separate
question for `check`.

### Carry the recording into a design review

Attach the missing-marker recording to the review of the same model.
The inventory keeps the model checks and the recorded implementation
mismatch as separate findings.

```bash
case_dir="$evidence/missing-marker"
review_model="$case_dir/inbox.model"
attachment=(--operation-recording Split "$case_dir/mapping.json" "$case_dir/recording.json")
"$cli" review inventory "$review_model" "${attachment[@]}" > "$evidence/inventory.json"
"$cli" review draft "$review_model" "$evidence/inventory.json" "${attachment[@]}" > "$evidence/review.md"
```

Find **Recording 12** after the eleven declared checks. Explain that the
receiver acknowledged delivery while the marker was missing, and cite
the recording with `<!-- workbench-cite: 12 -->`. Account for every other
finding exactly once. A citation follows your explanation. For an
omission, put the reason inside the marker. For example, replace the
pending marker for finding 1 with this line if it is outside your review.

```markdown
<!-- workbench-omit: 1 This review covers the recorded discrepancy. -->
```

Place each marker on its own unindented line outside code fences. Keep
the inventory digest marker from the draft. Run verification with the
same model, inventory and attachment.

```bash
"$cli" review verify "$review_model" "$evidence/inventory.json" "$evidence/review.md" "${attachment[@]}"
```

Verification repeats the conformance check with the exact mapping and
recording. Exit status 0 confirms reproduction and citation coverage,
including the reproduced mismatch here. Unresolved evidence gives
exit status 3. The reviewer still decides whether the prose accurately
explains the finding.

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
separate recordings. Copy the download ending in `through-1.json`
to `$evidence/before.json` and the one ending in `through-2.json` to
`$evidence/through.json`. Use downloads from this fresh capture.

```sh
"$cli" check-recording "$model" --scenario Safe --mapping "$mapping" \
  --recording "$evidence/before.json" --json > "$evidence/before.check.json"
status=0
"$cli" check-recording "$model" --scenario Safe --mapping "$mapping" \
  --recording "$evidence/through.json" --json > "$evidence/through.check.json" || status=$?
test "$status" -eq 1
```

The first file ends after submit and matches. The second also includes
the delivery and repeats the disagreement at command 2, returning exit code 1.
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

Next, [test a Rust receiver](rust-conformance-tutorial.md) whose marker
is hidden from the test. Predict when the fault becomes visible.

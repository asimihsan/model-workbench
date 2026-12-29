# A late acknowledgment after reset

A client receives two events from a server. An acknowledgment tells the
server which event the client has received. The server stores a cursor
so it can resume sending from the next event after a reconnect.

Suppose the client asks to start over. Accepting the reset clears the
cursor and starts a new replay generation. A delayed acknowledgment from
the original generation can still arrive. If the server uses it to
advance the cursor, it can skip an event in the new replay.

[`replay_identity.model`](replay_identity.model) starts with the first
event confirmed. It lets the server send the second event, accept a
reset, crash, and reconnect. Replay sends the first event before the
original acknowledgment arrives. A generation check rejects that old
acknowledgment. The current acknowledgments then let both events finish.
Ignoring the generation lets the stale acknowledgment jump the cursor
to the second event before the new replay sends it.

The fixture uses one client, two events, and one crash after reset
acceptance. The safety check covers the reachable states in this scope.
The delivery witness shows one successful schedule.

## Inspect the schedules

Build the CLI with the current revision embedded, then run the
conformance script into a new output directory.

```sh
revision=$(git rev-parse HEAD)
MODEL_WORKBENCH_REVISION="$revision" mise exec -- cargo build --locked -p model-workbench-cli
mise exec -- python -I -B examples/replay-identity/conformance/schedule.py \
  --workbench target/debug/model-workbench --revision "$revision" \
  --output target/replay-identity-case
```

The script checks safety, strictly replays both traces against the saved
model, and compares each typed checkpoint with independently specified
values. The output contains the model, both traces, and `case.json`.

## Run the schedules against SQLite

With the same CLI build, run the process-backed receiver into another
new directory.

```sh
mise exec -- python -B examples/replay-identity/conformance/run.py \
  --workbench target/debug/model-workbench --revision "$revision" \
  --output target/replay-identity-sqlite
```

The script waits for the reset transaction to commit, sends SIGKILL,
and opens SQLite from a separate read-only connection. It checks the
stored cursor and generation before reconnect and in the replacement
process. The first difference appears when both receivers handle the
same original acknowledgment. One rejects it and later delivers the
second event, while the faulty receiver accepts it and thinks it has
finished. See `sqlite.json` for the process IDs, exit status, and
state comparisons.

## Recheck the independently recorded run

From the repository root, run both recording checks in a new output
directory.

```sh
revision=$(git rev-parse HEAD)
mise run conformance:recovery -- "$revision" target/replay-identity-recorded
```

The Python producer saves replies and durable observations in
`recording.json`. It compares them with a strictly replayed model
schedule. The Rust matcher reads the same recording and checks which
modeled transitions each caller input and observation allow. For a
request for the next event, it considers all three modeled sends before
checking the worker's reply.

In `frontier.json`, `bound` matches the recording. `unbound_contrast`
first disagrees at step eight. The recording contains a rejected
acknowledgment and an unchanged cursor, while the Unbound model would
accept that acknowledgment and advance the cursor.

The terminal reply is checked separately from the eleven modeled steps.
A missing durable observation or terminal reply leaves the result
unresolved. The result covers this recording and its observed fields.

The process runner shared with Durable Inbox compares each CLI report
with the Rust library result. It writes their outcomes and report
digests to `process-conformance.json`. The normalized inputs and CLI
receipts are in `target/replay-identity-recorded/recording-exports`.
You can recheck the Unbound comparison directly.

```sh
target/debug/model-workbench check-recording \
  target/replay-identity-recorded/replay_identity.model --scenario Unbound \
  --mapping target/replay-identity-recorded/recording-exports/mapping.json \
  --recording target/replay-identity-recorded/recording-exports/unbound_contrast.recording.json
```

The command reports a mismatch and exits with code 1. The export manifest
binds the normalized input to the original Bound capture and its separate
process and terminal evidence.

## Check what the observations can distinguish

The recovery task saves five observation controls in
`recording-exports/observation-controls`. Each case retains the mapping,
recording and report.

| Change at the stale acknowledgment | Result |
| --- | --- |
| The required cursor observation is missing | Unresolved at step 8 |
| The cursor is optional and missing, with replies still distinguished | Mismatch at step 8 |
| The mapper treats stale acceptance as rejection, with the cursor still observed | Mismatch at step 8 |
| Both distinctions are removed | Mismatch at step 9 |
| Both distinctions are removed and the recording stops at step 8 | Unresolved at step 9 |

The cursor and reply can each expose the step 8 disagreement. With both
distinctions removed, the next confirmation is still impossible in the
Unbound model because its cursor has already advanced to the second event.
An interrupted recording never supplies that next observation. These
controls change the compared evidence. The original SQLite capture stays
available to audit the mapping.

## Reduce a generated failure

The recovery task also writes `replay-identity-campaign.json`. The Rust
campaign chooses commands from the enabled model actions using a fixed
seed. It can add read-only observations between commands. Every
candidate schedule is checked against the model before a fresh SQLite
receiver executes it.

Each capture has a 120-second process deadline
and a 256 KiB output limit. A receiver barrier timeout or capture limit
leaves the attempt unresolved and the command exits with status 3.
Reads between crash and restart retain the crashed worker's process ID
and exit status. A restart must report a different process ID.

The faulty receiver accepts a late acknowledgment from the original
generation and advances the cursor from empty to the second event.
The reducer removes contiguous sections only when a fresh receiver
repeats that same failure. The saved evidence includes the generated
schedule, the reduced schedule, and both runs against the repaired
receiver. Its generation check rejects the acknowledgment and leaves
the cursor empty.

The model test takes the original 12-command seed-three schedule and
tries ordered subsequences from length zero upward. It checks legality
and the selected stale-acknowledgment path for each candidate. The first match has eight commands and matches the
deletion reducer's schedule. This bound covers ordered subsequences
of that recorded schedule. The fresh receiver runs establish that
the selected failure and its repair reproduce.

## Exercise the stale-acknowledgment window

The recovery qualification compares eight paired seeds with the same
16-command and model-work limits. Both strategies select enabled
commands. The guided strategy sends the original event before requesting
a reset, favors the crash when it is enabled, and delivers the old
acknowledgment before a fresh one can advance the cursor.

The seeded strategy reached the window in two of eight cases. The
guided strategy reached it in every case with the same eight commands.
Every reached schedule replayed against the model and ran on both SQLite
receivers. The faulty receiver accepted the original acknowledgment and
advanced to the second event. The repaired receiver rejected it and
kept the cursor empty. A seed that failed to reach the window supplied
no receiver observation for that window.

## Rerun the saved regression

Keep the campaign file after generating a failure. Rerun its minimized
case from the repository root with the example binary built by
`conformance:recovery`.

```sh
mise exec -- target/debug/examples/replay_identity_frontier --replay-campaign \
  target/replay-identity-recorded/replay-identity-campaign.json
```

The command rebuilds the saved commands against the same model source,
scenario, property, and configuration before starting either receiver.
It checks the original mismatch and repair observations, then compares
them with fresh observations from two new databases. The faulty
receiver accepts the old acknowledgment at step eight and advances the
cursor. The repaired receiver rejects it and leaves the cursor empty.
Process IDs can differ across runs.

The recovery task runs this check and saves
`replay-identity-regression.json` alongside the campaign. It includes
the campaign digest, the command list, the first mismatch, and both
fresh captures. Keep both files to reproduce the result without
repeating the randomized search.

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

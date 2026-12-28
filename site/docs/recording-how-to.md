# Instrument a SQLite receiver for recording checks

Start with the [Durable Inbox tutorial](recording-tutorial.md) for a
complete capture and comparison. Use the following steps when adapting
the experiment to another application.

1. Choose a declared behavioral invariant and an exact scenario and
   configuration. Save the model bytes and implementation revision with
   the capture.
2. Record the caller's command and arguments. When a call could apply
   an effect or find a duplicate, capture one delivery command and let
   the application determine the outcome. Save its actual reply or
   the observed test event at a defined point before the reply.
3. Choose a repeatable observation boundary after each command. Inspect
   initial state and durable effects through a separate SQLite connection.
   For a crash case, wait for the tested write barrier, terminate the
   process, and inspect the database again after restart. The capture
   should distinguish a timeout or interruption from a completed command.
4. Map those observations to typed fields. In Durable Inbox, the observed
   process phase maps to `phase`. Request IDs in the marker table map to
   `inbox`. Application rows map to `applications` for each identity.
   The model groups counts as `Never`, `Once`, or `Repeated`. Preserve
   exact counts in the raw capture if those distinctions matter later.
5. Map each caller command to every applicable modeled action. For a
   delivery, the destination and actual reply help distinguish a commit,
   a split effect, and a duplicate. Keep the mapping separate from the
   recording so you can test the same schema on several independent runs.
6. Export the normalized recording with the exact mapping digest. Run
   [check-recording](reference.md#recording-checks) and retain the report
   with the input files. If examination exhausts its budget or a required
   observation is missing, the result remains unresolved.

The observation mapping determines which defects this check can see.
Test a known defective receiver and a correct one through the same
adapter. To find what a field contributes, make it optional in a new
mapping and export a new recording without that field. Bind the new
recording to the new mapping digest. Omitting a required field would
make the check unresolved.

In the SQLite split-write case, the test event still identifies the
first disagreement without the marker observation. In a separate
volatile-marker control, observing only effects and replies delays
detection until after restart and redelivery.
See [the Durable Inbox explanation](durable-inbox.md#inbox-observation-controls)
for the supplied controls.

## Replay a reduced property test

The Durable Inbox property test lets Proptest remove retry inputs while
Workbench checks which commands the model permits. It retains the
reduced choices and the actual receiver observations. A fresh process
then runs the same choices against the faulty and repaired receivers.

```sh
evidence=$(mktemp -d)
mise run conformance:inbox -- "$(git rev-parse HEAD)" "$evidence"
cargo run --locked -p model-workbench --features model-session-study \
  --example inbox_sessions -- --replay-choice-regression "$evidence/inbox-proptest-regression.json"
```

The report explains where the faulty receiver applies the second
request twice and confirms that the repaired receiver completes the
same commands. The report identifies the exact saved input by digest.
Keep the original model and regression file together so the replay
can validate their identity.

Durable Inbox and Replay Identity share the seeded command chooser and
deletion reducer in `model-workbench-conformance`. You can use the crate
as a Rust dev dependency from the same checkout. Keep your adapter
responsible for resetting the implementation and observing the result.
For each candidate, confirm command legality and check that it reproduces
the same failure before accepting the reduction.

A session instance opens an observation frontier. The frontier's
`plan_command` checks that every compatible history permits a command
and advances through its modeled outcomes. Use it when rebuilding
the model portion of a recorded test recipe.
For an implementation run, compare the actual reply and observations
with the model frontier.

When a recording check returns a compatible model path, a Rust test can
use `SessionInstance::observe_compatible_response` to inspect a declared
response property along that path. Supply the same configuration and
grounded request identity. Workbench replays the path before evaluating
its response obligations. A request can remain pending at the end of the
finite path. Other compatible paths may have different obligations.

A Rust test can pass the trigger position and the same binding to
`SessionInstance::continue_compatible_response` to check fair futures
from the end of that path. A reported counterexample extends the modeled
path and can be replayed as a temporal trace.

In the browser, open the matching recording and check report, then choose
a response property declared for the recorded scenario. Enter `[]` for
an unquantified response. For a property quantified over requests, enter
one assignment to its variable. This example binds `r` to `First`.

```json
[{"name": "r", "value": {"kind": "atom", "value": {"sort": "Request", "name": "First"}}}]
```

Select **Observe response** to see where each obligation starts and
whether a later state discharges it. A cutoff limits the result to the
states Workbench could observe.

If an obligation is still pending after the whole path, select its
**Check fair futures** button. The check uses the recorded scenario’s
fairness assumptions. Select **Replay modeled failure** to verify the
hypothetical trace in the browser. You can also save it and run
`model-workbench replay` against the same model source. The saved
recording check continues to describe the original evidence.

A comparison test uses a handwritten Proptest reference machine for the
same Inbox commands. It must encode which commands are legal and what
they do. The Workbench test reuses the model for those decisions. Both
approaches need an adapter that sends caller inputs and observes the
receiver independently. See the
[Proptest state machine guide](https://proptest-rs.github.io/proptest/proptest/state-machine.html)
for the reference-machine approach.
